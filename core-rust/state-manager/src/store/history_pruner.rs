/* Copyright 2021 Radix Publishing Ltd incorporated in Jersey (Channel Islands).
 *
 * Licensed under the Radix License, Version 1.0 (the "License"); you may not use this
 * file except in compliance with the License. You may obtain a copy of the License at:
 *
 * radixfoundation.org/licenses/LICENSE-v1
 *
 * The Licensor hereby grants permission for the Canonical version of the Work to be
 * published, distributed and used under or by reference to the Licensor’s trademark
 * Radix ® and use of any unregistered trade names, logos or get-up.
 *
 * The Licensor provides the Work (and each Contributor provides its Contributions) on an
 * "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied,
 * including, without limitation, any warranties or conditions of TITLE, NON-INFRINGEMENT,
 * MERCHANTABILITY, or FITNESS FOR A PARTICULAR PURPOSE.
 *
 * Whilst the Work is capable of being deployed, used and adopted (instantiated) to create
 * a distributed ledger it is your responsibility to test and validate the code, together
 * with all logic and performance of that code under all foreseeable scenarios.
 *
 * The Licensor does not make or purport to make and hereby excludes liability for all
 * and any representation, warranty or undertaking in any form whatsoever, whether express
 * or implied, to any entity or person, including any representation, warranty or
 * undertaking, as to the functionality security use, value or other characteristics of
 * any distributed ledger nor in respect the functioning or value of any tokens which may
 * be created stored or transferred using the Work. The Licensor does not warrant that the
 * Work or any use of the Work complies with any law or regulation in any territory where
 * it may be implemented or used or that it will be appropriate for any specific purpose.
 *
 * Neither the licensor nor any current or former employees, officers, directors, partners,
 * trustees, representatives, agents, advisors, contractors, or volunteers of the Licensor
 * shall be liable for any direct or indirect, special, incidental, consequential or other
 * losses of any kind, in tort, contract or otherwise (including but not limited to loss
 * of revenue, income or profits, or loss of use or data, or loss of reputation, or loss
 * of any economic or other opportunity of whatsoever nature or howsoever arising), arising
 * out of or in connection with (without limitation of any use, misuse, of any ledger system
 * or use made or its functionality or any performance or operation of any code or protocol
 * caused by bugs or programming or logic errors or otherwise);
 *
 * A. any offer, purchase, holding, use, sale, exchange or transmission of any
 * cryptographic keys, tokens or assets created, exchanged, stored or arising from any
 * interaction with the Work;
 *
 * B. any failure in a transmission or loss of any token or assets keys or other digital
 * artefacts due to errors in transmission;
 *
 * C. bugs, hacks, logic errors or faults in the Work or any communication;
 *
 * D. system software or apparatus including but not limited to losses caused by errors
 * in holding or transmitting tokens by any third-party;
 *
 * E. breaches or failure of security including hacker attacks, loss or disclosure of
 * password, loss of private key, unauthorised use or misuse of such passwords or keys;
 *
 * F. any losses including loss of anticipated savings or other benefits resulting from
 * use of the Work or any changes to the Work (however implemented).
 *
 * You are solely responsible for; testing, validating and evaluation of all operation
 * logic, functionality, security and appropriateness of using the Work for any commercial
 * or non-commercial purpose and for any reproduction or redistribution by You of the
 * Work. You assume all risks associated with Your use of the Work and the exercise of
 * permissions under this License.
 */

//! Production history pruning (radixd F1, plan §3.5.6): a periodic task that deletes the history
//! of transactions older than the kept window, in small atomic batches with a cursor in the
//! database. It never prunes without permission: the node only goes below the state version
//! written in the "allowed" file (radixd writes it once the exported copies of that history are
//! verified; F4-10). Without the file, it does nothing.
//!
//! Configured by environment, like the RocksDB tuning of R1, so the Java configuration does not
//! change: `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` turns it on.

use std::path::{Path, PathBuf};

use crate::prelude::*;
use crate::store::rocks_db::HistoryBatchStats;

/// Transactions can be valid for up to this many epochs (`max_epoch_range`): their intent hashes
/// guard against replay for that long, so no pruning reaches into it (H4).
pub const INTENT_REPLAY_EPOCHS: u64 = 8_640;
/// Margin on top of the replay window: about half a day of epochs.
pub const INTENT_REPLAY_MARGIN_EPOCHS: u64 = 144;

/// How the pruner runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPrunerConfig {
    /// Completed epochs of history kept (raised to the intent replay window if lower).
    pub keep_epochs: u64,
    /// The file holding the highest state version radixd allows pruning below.
    pub allowed_file: PathBuf,
    /// Transactions per atomic batch.
    pub batch_versions: u64,
    /// Batches per run, at most.
    pub batches_per_run: u32,
    /// Pause between batches, so the node's own work goes first.
    pub pause_between_batches: Duration,
    /// Time between runs.
    pub interval: Duration,
}

impl HistoryPrunerConfig {
    /// The configuration from the environment, or `None` when pruning is off.
    pub fn from_env(db_path: &Path) -> Option<Self> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let num = |name: &str, default: u64| {
            var(name)
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(default)
        };
        let keep_epochs = var("RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS")?.parse().ok()?;
        Some(Self {
            keep_epochs,
            allowed_file: var("RADIXDLT_HISTORY_PRUNING_ALLOWED_FILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| db_path.join("history_pruning_allowed")),
            batch_versions: num("RADIXDLT_HISTORY_PRUNING_BATCH_VERSIONS", 10_000).max(1),
            batches_per_run: u32::try_from(num("RADIXDLT_HISTORY_PRUNING_BATCHES_PER_RUN", 100))
                .unwrap_or(u32::MAX)
                .max(1),
            pause_between_batches: Duration::from_millis(num(
                "RADIXDLT_HISTORY_PRUNING_PAUSE_MS",
                20,
            )),
            interval: Duration::from_secs(num("RADIXDLT_HISTORY_PRUNING_INTERVAL_SECS", 60).max(1)),
        })
    }

    /// Where each run writes its [`PruningStatus`]: next to the allowed file.
    pub fn status_file(&self) -> PathBuf {
        self.allowed_file
            .with_file_name("history_pruning_status.json")
    }

    /// The epochs kept: the configured count, never less than the replay window and its margin.
    pub fn effective_keep_epochs(&self) -> u64 {
        self.keep_epochs
            .max(INTENT_REPLAY_EPOCHS + INTENT_REPLAY_MARGIN_EPOCHS)
    }
}

/// Epoch ranges (inclusive start, exclusive end; keys of the epoch proofs) whose epoch-change
/// receipts the boot's readiness scan reads: for each signalled-readiness update, from its lower
/// bound minus its longest required support to one past the epoch it was enacted at, or to the
/// top when it was not enacted. Measured on copies of both networks with `prune_copy`.
pub fn readiness_receipt_ranges(
    triggers: &[ProtocolUpdateTrigger],
    enacted: &[(ProtocolVersionName, u64)],
) -> Vec<(u64, u64)> {
    let mut ranges: Vec<(u64, u64)> = triggers
        .iter()
        .filter_map(|t| match &t.enactment_condition {
            ProtocolUpdateEnactmentCondition::EnactAtStartOfEpochIfValidatorsReady {
                lower_bound_inclusive,
                readiness_thresholds,
                ..
            } => {
                let support = readiness_thresholds
                    .iter()
                    .map(|r| r.required_consecutive_completed_epochs_of_support)
                    .max()
                    .unwrap_or(0);
                let to = enacted
                    .iter()
                    .find(|(name, _)| *name == t.next_protocol_version)
                    .map_or(u64::MAX, |(_, epoch)| epoch.saturating_add(2));
                Some((lower_bound_inclusive.number().saturating_sub(support), to))
            }
            _ => None,
        })
        .collect();
    ranges.sort_unstable();
    ranges
}

/// The last run that pruned something: transactions, milliseconds, Unix time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastPrune {
    pub transactions: u64,
    pub ms: u64,
    pub unix: u64,
}

/// What the pruner saw at its last run, for `radixd storage status`. Schema 1; versions are state
/// versions. `allowed` is `null` while radixd has not given permission, `floor` while the ledger
/// is younger than the kept window, `last_prune` while nothing was pruned since the node started.
/// `updated_unix` is the last run, pruning or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PruningStatus {
    pub keep_epochs: u64,
    pub first_kept_version: u64,
    pub floor: Option<u64>,
    pub allowed: Option<u64>,
    pub last_prune: Option<LastPrune>,
    pub updated_unix: u64,
}

impl PruningStatus {
    /// The JSON text, written by hand (the crate has no JSON dependency outside tests).
    pub fn to_json(&self) -> String {
        let opt = |v: Option<u64>| v.map_or("null".to_owned(), |n| n.to_string());
        let last = self.last_prune.map_or("null".to_owned(), |l| {
            format!(
                "{{\"transactions\":{},\"ms\":{},\"unix\":{}}}",
                l.transactions, l.ms, l.unix
            )
        });
        format!(
            "{{\"schema\":1,\"keep_epochs\":{},\"first_kept_version\":{},\"floor\":{},\"allowed\":{},\"last_prune\":{},\"updated_unix\":{}}}",
            self.keep_epochs,
            self.first_kept_version,
            opt(self.floor),
            opt(self.allowed),
            last,
            self.updated_unix,
        )
    }
}

/// Writes through a temporary file and a rename, so a reader never sees half a file.
fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Where pruning stops: the start of the kept window or the version radixd allows, whichever is
/// lower. `None`, so nothing is pruned, while either is unknown.
fn prune_target(
    floor: Option<StateVersion>,
    allowed: Option<StateVersion>,
) -> Option<StateVersion> {
    Some(floor?.min(allowed?))
}

/// While pruning goes on, its log line comes this often at most.
const LOG_EVERY: Duration = Duration::from_secs(600);

/// What was pruned since the last log line, added up so that a long catch-up is one line every
/// [`LOG_EVERY`] and not one per run.
#[derive(Default)]
struct Unlogged {
    /// The first and last versions of the runs added up; `None` when there is nothing to tell.
    versions: Option<(u64, u64)>,
    totals: HistoryBatchStats,
    runs: u32,
    busy: Duration,
    target: u64,
    last_line: Option<std::time::Instant>,
}

impl Unlogged {
    fn add(&mut self, (from, to): (u64, u64), stats: &HistoryBatchStats, busy: Duration) {
        self.versions = Some((self.versions.map_or(from, |(first, _)| first), to));
        self.totals.transactions += stats.transactions;
        self.totals.hash_rows += stats.hash_rows;
        self.totals.kept_receipts += stats.kept_receipts;
        self.runs = self.runs.saturating_add(1);
        self.busy += busy;
    }

    /// The line to log at `now`, if there is something to tell and the last one is old enough.
    fn line(&mut self, now: std::time::Instant) -> Option<String> {
        let recent = |last| now.saturating_duration_since(last) < LOG_EVERY;
        if self.last_line.is_some_and(recent) {
            return None;
        }
        let (from, to) = self.versions?;
        let line = format!(
            "history pruning: versions {from}..{to} pruned, runs: {} ({} transactions, {} hash index rows, {} epoch-change receipts kept), {} ms of work; pruning may go up to version {}",
            self.runs,
            self.totals.transactions,
            self.totals.hash_rows,
            self.totals.kept_receipts,
            self.busy.as_millis(),
            self.target,
        );
        *self = Self {
            last_line: Some(now),
            ..Self::default()
        };
        Some(line)
    }
}

/// The periodic pruner.
pub struct HistoryPruner {
    database: Arc<DbLock<ActualStateManagerDatabase>>,
    config: HistoryPrunerConfig,
    triggers: Vec<ProtocolUpdateTrigger>,
    /// Kept across runs, so a run with nothing to do does not hide the last real one.
    last_prune: std::sync::Mutex<Option<LastPrune>>,
    unlogged: std::sync::Mutex<Unlogged>,
}

impl HistoryPruner {
    pub fn new(
        database: Arc<DbLock<ActualStateManagerDatabase>>,
        config: HistoryPrunerConfig,
        network: &NetworkDefinition,
    ) -> Self {
        Self {
            database,
            config,
            triggers: resolve_protocol_config(network).protocol_update_triggers,
            last_prune: std::sync::Mutex::new(None),
            unlogged: std::sync::Mutex::default(),
        }
    }

    pub fn interval(&self) -> Duration {
        self.config.interval
    }

    /// The version radixd allows pruning below, from its file; `None` when absent or unreadable.
    fn allowed(&self) -> Option<StateVersion> {
        std::fs::read_to_string(&self.config.allowed_file)
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
            .map(StateVersion::of)
    }

    fn unlogged(&self) -> std::sync::MutexGuard<'_, Unlogged> {
        self.unlogged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// One run: up to `batches_per_run` batches towards the target. Returns the transactions
    /// pruned. Reads and deletes only history below the kept window, as the proofs GC does, so it
    /// uses direct access without locking the database. Every run ends by writing the status
    /// file radixd reads (`storage status`), even when it pruned nothing.
    pub fn run(&self) -> u64 {
        let started = std::time::Instant::now();
        let allowed = self.allowed();
        let database = self.database.access_direct();
        let floor = database.get_latest_epoch_proof().and_then(|latest| {
            let floor_epoch = latest
                .ledger_header
                .epoch
                .number()
                .checked_sub(self.config.effective_keep_epochs())?;
            // The epoch-change transaction that starts the floor epoch, and everything after it,
            // stay.
            database
                .get_epoch_proof(Epoch::of(floor_epoch))
                .map(|proof| proof.ledger_header.state_version)
        });
        let mut cursor = database
            .get_history_pruning_progress()
            .or_else(|| database.get_first_stored_transaction_version())
            .unwrap_or(StateVersion::of(1));
        let target = prune_target(floor, allowed);
        let from = cursor;
        let mut totals = HistoryBatchStats::default();
        if let Some(target) = target.filter(|t| cursor < *t) {
            let keep = self.kept_receipt_versions(database.deref(), cursor, target);
            for _ in 0..self.config.batches_per_run {
                if cursor >= target {
                    break;
                }
                let to = StateVersion::of(
                    cursor
                        .number()
                        .saturating_add(self.config.batch_versions)
                        .min(target.number()),
                );
                let stats = database.prune_history_batch(cursor, to, &keep);
                totals.transactions += stats.transactions;
                totals.hash_rows += stats.hash_rows;
                totals.kept_receipts += stats.kept_receipts;
                cursor = to;
                std::thread::sleep(self.config.pause_between_batches);
            }
            let mut unlogged = self.unlogged();
            unlogged.add((from.number(), cursor.number()), &totals, started.elapsed());
            unlogged.target = target.number();
        }
        // Also after a run with nothing to prune: it tells what the runs before it left untold.
        let line = self.unlogged().line(std::time::Instant::now());
        if let Some(line) = line {
            info!("{line}; RSS {} MB", rss_mb());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut last_prune = self
            .last_prune
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if totals.transactions > 0 {
            *last_prune = Some(LastPrune {
                transactions: totals.transactions,
                ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                unix: now,
            });
        }
        let status = PruningStatus {
            keep_epochs: self.config.effective_keep_epochs(),
            first_kept_version: cursor.number(),
            floor: floor.map(|v| v.number()),
            allowed: allowed.map(|v| v.number()),
            last_prune: *last_prune,
            updated_unix: now,
        };
        // Best effort: radixd only shows it; a full disk must not stop pruning.
        let _ = write_atomically(&self.config.status_file(), &status.to_json());
        totals.transactions
    }

    /// The epoch-change receipts in `[from, to)` that the boot's readiness scan reads.
    fn kept_receipt_versions(
        &self,
        database: &ActualStateManagerDatabase,
        from: StateVersion,
        to: StateVersion,
    ) -> Vec<StateVersion> {
        let enacted: Vec<(ProtocolVersionName, u64)> = database
            .get_protocol_update_init_proof_iter(StateVersion::pre_genesis())
            .filter_map(|proof| {
                let header = proof.ledger_header;
                Some((
                    header.next_protocol_version?,
                    header.next_epoch?.epoch.number(),
                ))
            })
            .collect();
        let mut kept = Vec::new();
        for (from_epoch, to_epoch) in readiness_receipt_ranges(&self.triggers, &enacted) {
            for proof in database.get_next_epoch_proof_iter(Epoch::of(from_epoch)) {
                let epoch = proof
                    .ledger_header
                    .next_epoch
                    .as_ref()
                    .map(|n| n.epoch.number());
                if epoch.is_none_or(|e| e >= to_epoch) {
                    break;
                }
                let version = proof.ledger_header.state_version;
                if version >= to {
                    break;
                }
                if version >= from {
                    kept.push(version);
                }
            }
        }
        kept.sort_unstable();
        kept.dedup();
        kept
    }
}

fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .map_or(0, |kb| kb / 1024)
}

#[cfg(test)]
#[path = "history_pruner_tests.rs"]
mod tests;
