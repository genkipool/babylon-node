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

use crate::prelude::*;

use crate::store::column_families::*;
use crate::store::historical_state::StateTreeBasedSubstateDatabase;
use crate::store::traits::*;
use rocksdb::*;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------------------------
// RocksDB tuning (zstd, large blocks for archival CFs, shared block cache, capped WAL in the stock
// directory, bounded info-LOG rotation, optional periodic compaction, optional one-shot verified
// recompression). Every knob is controlled by an environment variable; see the accompanying
// documentation for defaults and the deployment runbook.
// ---------------------------------------------------------------------------------------------

/// Block cache shared by all column families (instead of one small cache per CF).
static BLOCK_CACHE: OnceLock<Cache> = OnceLock::new();

/// Reads an env var expressed in MiB and returns the value converted to bytes.
fn env_mb_as_bytes(var_name: &str, default_mb: u64) -> u64 {
    std::env::var(var_name)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(default_mb)
        * 1024
        * 1024
}

/// Reads a "0"/"1"-style env var as a boolean flag (anything other than "0" means true).
fn env_flag(var_name: &str, default: bool) -> bool {
    match std::env::var(var_name) {
        Ok(v) => v != "0",
        Err(_) => default,
    }
}

fn shared_block_cache() -> &'static Cache {
    BLOCK_CACHE.get_or_init(|| {
        let cache_bytes = env_mb_as_bytes("RADIXDLT_ROCKSDB_BLOCK_CACHE_SIZE_MB", 2048);
        Cache::new_lru_cache(cache_bytes as usize)
    })
}

/// Block cache of the receipts table alone, holding the index blocks of its files too; 0 keeps the
/// table in the shared cache, with those indexes loaded outside it.
///
/// On mainnet the receipts' indexes take some 740 MiB of the 800 MiB of all the tables, and once
/// loaded they stay for as long as their file is open. Executing, voting and committing only ever
/// write this table: it is read when serving the history and once at start. So only its readers
/// pay for an index block that has left the cache, and the tables that execution reads keep their
/// indexes loaded, and the shared cache for themselves.
fn receipts_block_cache() -> Option<Cache> {
    let cache_bytes = env_mb_as_bytes("RADIXDLT_ROCKSDB_RECEIPTS_CACHE_SIZE_MB", 64);
    (cache_bytes > 0).then(|| {
        let mut cache_opts = LruCacheOptions::default();
        cache_opts.set_capacity(cache_bytes as usize);
        // One shard: RocksDB would cut a cache this small into pieces that an index block does
        // not fit in, and read it from disk again for every row.
        cache_opts.set_num_shard_bits(0);
        Cache::new_lru_cache_opts(&cache_opts)
    })
}

/// `own_cache`: a cache for this table alone, which then holds its index blocks as well.
fn tuned_cf_options(
    block_size_bytes: usize,
    target_file_bytes: Option<u64>,
    own_cache: Option<Cache>,
) -> Options {
    let mut cf_opts = Options::default();

    // Larger SST files for the archival CFs: a mainnet ledger in 64 MiB targets measured 62 085
    // SST files with a 10.5 MB median (2026-12-07), close to the open-file limit. The target only
    // shapes new compaction output; keys, values and reads are unchanged.
    if let Some(bytes) = target_file_bytes {
        cf_opts.set_target_file_size_base(bytes);
    }

    if env_flag("RADIXDLT_ROCKSDB_ALL_LEVEL_ZSTD", true) {
        cf_opts.set_compression_type(DBCompressionType::Zstd);
        cf_opts.set_bottommost_compression_type(DBCompressionType::Zstd);
    }

    let mut block_opts = BlockBasedOptions::default();
    block_opts.set_block_size(block_size_bytes);
    match own_cache {
        Some(cache) => {
            block_opts.set_block_cache(&cache);
            block_opts.set_cache_index_and_filter_blocks(true);
        }
        None => block_opts.set_block_cache(shared_block_cache()),
    }
    cf_opts.set_block_based_table_factory(&block_opts);

    if let Ok(write_buffer_mb) = std::env::var("RADIXDLT_ROCKSDB_DB_WRITE_BUFFER_SIZE_MB") {
        if let Ok(write_buffer_mb) = write_buffer_mb.parse::<u64>() {
            cf_opts.set_write_buffer_size((write_buffer_mb * 1024 * 1024) as usize);
        }
    }

    // Opt-in: SST files older than this become eligible for RocksDB's normal (throttled,
    // non-blocking) background compaction, so old data converges onto the current options.
    // Unset or 0 = disabled (RocksDB default).
    if let Ok(hours) = std::env::var("RADIXDLT_ROCKSDB_PERIODIC_COMPACTION_HOURS") {
        if let Ok(hours) = hours.parse::<u64>() {
            cf_opts.set_periodic_compaction_seconds(hours * 3600);
        }
    }

    cf_opts
}

fn column_family_descriptors(names: &[&str]) -> Vec<ColumnFamilyDescriptor> {
    let archival_block_size: usize = std::env::var("RADIXDLT_ROCKSDB_LARGE_BLOCK_SIZE_KB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(64)
        * 1024;
    const DEFAULT_BLOCK_SIZE: usize = 4 * 1024;
    // 0 keeps RocksDB's default (64 MiB) for the archival CFs too.
    let archival_target_file_mb = std::env::var("RADIXDLT_ROCKSDB_TARGET_FILE_SIZE_MB")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(256);
    let archival_target_file_bytes =
        (archival_target_file_mb > 0).then(|| archival_target_file_mb * 1024 * 1024);

    // 22 of the 26 column families: everything append-only/historical plus the 3 index CFs.
    // Excluded (tiny, single-record or metadata): VertexStoreCf, ExtensionsDataCf,
    // ExecutedScenariosCf, LedgerProofsGcProgressCf.
    let archival: &[&str] = &[
        RawLedgerTransactionsCf::NAME,
        CommittedTransactionIdentifiersCf::NAME,
        TransactionReceiptsCf::NAME,
        LocalTransactionExecutionsCf::NAME,
        IntentHashesCf::NAME,
        NotarizedTransactionHashesCf::NAME,
        LedgerTransactionHashesCf::NAME,
        FinalizedSubintentHashesCf::NAME,
        LedgerProofsCf::NAME,
        EpochLedgerProofsCf::NAME,
        ProtocolUpdateInitLedgerProofsCf::NAME,
        ProtocolUpdateExecutionLedgerProofsCf::NAME,
        TransactionAccuTreeSlicesCf::NAME,
        ReceiptAccuTreeSlicesCf::NAME,
        StateTreeNodesCf::NAME,
        StaleStateTreePartsCf::NAME,
        SubstatesCf::NAME,
        SubstateNodeAncestryRecordsCf::NAME,
        AssociatedStateTreeValuesCf::NAME,
        AccountChangeStateVersionsCf::NAME,
        TypeAndCreationIndexedEntitiesCf::NAME,
        BlueprintAndCreationIndexedObjectsCf::NAME,
    ];

    names
        .iter()
        .map(|cf| {
            let (block_size, target_file_bytes) = if archival.contains(cf) {
                (archival_block_size, archival_target_file_bytes)
            } else {
                (DEFAULT_BLOCK_SIZE, None)
            };
            let own_cache = (*cf == TransactionReceiptsCf::NAME)
                .then(receipts_block_cache)
                .flatten();
            ColumnFamilyDescriptor::new(
                cf.to_string(),
                tuned_cf_options(block_size, target_file_bytes, own_cache),
            )
        })
        .collect()
}

/// Moves write-ahead logs that an earlier build of this fork kept in `<db>/wal` back into the
/// database directory, where the stock build keeps and replays them, before the database opens.
/// RocksDB only replays logs found in its WAL directory, so with the logs in different places a
/// stock build opening a fork-built database (rollback, `update apply`, a restored snapshot) would
/// skip them and silently lose the newest writes, leaving column families out of step. Keeping the
/// stock layout makes the two builds interchangeable in both directions, also after a crash. Runs
/// while nothing has the database open. WAL files are `<number>.log`; RocksDB's info logs (`LOG`,
/// `LOG.old.*`) are not touched.
fn relocate_write_ahead_logs(old_wal_dir: &std::path::Path, db_dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(old_wal_dir) else {
        return; // no old WAL directory: nothing to move
    };
    let logs: Vec<std::path::PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "log")
                && p.file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    for log in logs {
        let target = db_dir.join(log.file_name().expect("a WAL file has a name"));
        if target.exists() {
            panic!(
                "WAL {} exists both in {} and in the database directory: refusing to guess which to replay",
                log.display(),
                old_wal_dir.display()
            );
        }
        std::fs::rename(&log, &target).expect("cannot move a WAL file into the database directory");
        info!(
            "moved write-ahead log {} into {}",
            log.display(),
            db_dir.display()
        );
    }
    // Only an empty directory is removed; anything else in it is left for the operator.
    let _ = std::fs::remove_dir(old_wal_dir);
}

fn tuned_db_options() -> Options {
    let mut db_opts = Options::default();
    db_opts.create_if_missing(true);
    db_opts.create_missing_column_families(true);

    let max_wal_bytes = env_mb_as_bytes("RADIXDLT_ROCKSDB_MAX_TOTAL_WAL_SIZE_MB", 1024);
    db_opts.set_max_total_wal_size(max_wal_bytes);

    let max_open_files: i32 = std::env::var("RADIXDLT_ROCKSDB_MAX_OPEN_FILES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    db_opts.set_max_open_files(max_open_files);

    // RocksDB keeps up to 1000 rotated info logs (LOG.old.*) by default, one per DB open.
    db_opts.set_keep_log_file_num(10);

    db_opts
}

/// Extracts the numeric part of an SST file name as reported by `DB::live_files()`
/// (e.g. `"/000218.sst"` -> `218`).
fn sst_file_number(name: &str) -> Option<u64> {
    name.trim_start_matches('/')
        .strip_suffix(".sst")?
        .parse()
        .ok()
}

/// One-shot, self-verifying rewrite of every SST file with the currently configured
/// compression and block size.
///
/// `compact_range_cf_opt()` returns nothing (both the Rust binding and the RocksDB C API drop
/// the `Status` of `CompactRange`), so a failed or aborted compaction is indistinguishable from
/// a successful one at the call site. For that reason this function verifies the outcome
/// itself: every SST file which existed before the compaction of a column family (i.e. has a
/// file number not greater than the highest one seen at start) must be gone afterwards.
///
/// Only if all column families pass that check, a marker file is written next to the database
/// directory. While the marker exists, this function is a no-op, so a leftover
/// `RADIX_RUN_FULL_COMPACTION_ONCE=1` does not trigger another multi-hour compaction.
fn run_one_shot_recompression(db: &DB, root_path: &std::path::Path) {
    const TAG: &str = "[rocksdb-tuning]";
    let marker_path = root_path.with_file_name("state_manager_recompression.done");
    if marker_path.exists() {
        eprintln!(
            "{TAG} marker {} exists: recompression already verified, skipping.",
            marker_path.display()
        );
        return;
    }

    let files_before = match db.live_files() {
        Ok(files) => files,
        Err(err) => {
            eprintln!("{TAG} could not list live files ({err}); NOT compacting.");
            return;
        }
    };
    let max_old_file_number = files_before
        .iter()
        .filter_map(|file| sst_file_number(&file.name))
        .max()
        .unwrap_or(0);
    let total_bytes_before: u64 = files_before.iter().map(|file| file.size as u64).sum();
    eprintln!(
        "{TAG} one-shot recompression starting: {} SST files, {} bytes, highest pre-existing file number {}. This can take hours on a large ledger.",
        files_before.len(),
        total_bytes_before,
        max_old_file_number
    );

    // Without `Force`, RocksDB's default (`kIfHaveCompactionFilter`) skips the bottommost level,
    // which is where almost all historical data lives, making a "full compaction" a near no-op.
    let mut compact_opts = CompactOptions::default();
    compact_opts.set_bottommost_level_compaction(BottommostLevelCompaction::Force);

    let overall_start = std::time::Instant::now();
    let mut all_rewritten = true;
    for name in ALL_STATE_MANAGER_COLUMN_FAMILIES {
        let cf = db.cf_handle(name).expect("column family handle must exist");
        let bytes_before: u64 = files_before
            .iter()
            .filter(|file| file.column_family_name == name)
            .map(|file| file.size as u64)
            .sum();
        eprintln!("{TAG} compacting '{name}' ({bytes_before} bytes, forcing bottommost level) ...");
        let cf_start = std::time::Instant::now();
        db.compact_range_cf_opt(cf, None::<&[u8]>, None::<&[u8]>, &compact_opts);
        let elapsed = cf_start.elapsed();

        let files_after = match db.live_files() {
            Ok(files) => files,
            Err(err) => {
                eprintln!(
                    "{TAG} FAILED '{name}': could not list live files after compaction ({err})."
                );
                all_rewritten = false;
                continue;
            }
        };
        let cf_files_after = files_after
            .iter()
            .filter(|file| file.column_family_name == name)
            .collect::<Vec<_>>();
        let bytes_after: u64 = cf_files_after.iter().map(|file| file.size as u64).sum();
        // A file whose number cannot be parsed is conservatively treated as "not rewritten".
        let not_rewritten = cf_files_after
            .iter()
            .filter(|file| {
                sst_file_number(&file.name).is_none_or(|number| number <= max_old_file_number)
            })
            .collect::<Vec<_>>();
        let not_rewritten_bytes: u64 = not_rewritten.iter().map(|file| file.size as u64).sum();
        let background_errors = db
            .property_int_value_cf(cf, "rocksdb.background-errors")
            .ok()
            .flatten()
            .unwrap_or(0);

        if not_rewritten.is_empty() && background_errors == 0 {
            eprintln!(
                "{TAG} OK '{name}': {bytes_before} -> {bytes_after} bytes in {elapsed:?}, all pre-existing files rewritten."
            );
        } else {
            all_rewritten = false;
            let examples = not_rewritten
                .iter()
                .take(5)
                .map(|file| format!("{} (L{})", file.name, file.level))
                .collect::<Vec<_>>()
                .join(", ");
            eprintln!(
                "{TAG} FAILED '{name}': {} pre-existing files ({not_rewritten_bytes} bytes) were NOT rewritten after {elapsed:?}; background errors: {background_errors}; examples: [{examples}]",
                not_rewritten.len()
            );
        }
    }

    if all_rewritten {
        match std::fs::write(&marker_path, b"recompression verified\n") {
            Ok(()) => eprintln!(
                "{TAG} full recompression VERIFIED in {:?}; marker written to {}.",
                overall_start.elapsed(),
                marker_path.display()
            ),
            Err(err) => eprintln!(
                "{TAG} full recompression VERIFIED in {:?}, but the marker {} could not be written ({err}); unset RADIX_RUN_FULL_COMPACTION_ONCE manually.",
                overall_start.elapsed(),
                marker_path.display()
            ),
        }
    } else {
        eprintln!(
            "{TAG} recompression INCOMPLETE after {:?}: marker NOT written. Keep the RocksDB LOG file of this run (grep it for 'Manual compaction') before restarting.",
            overall_start.elapsed()
        );
    }
}

/// A listing of all column family names used by the Node.
///
/// This is directly needed to initialize the column families within the DB, but is also a nice
/// place to link to all of them (please see the documentation of each CF to learn about its
/// business purpose and DB schema) and to put the important general notes regarding all of them
/// (see below).
///
/// ## Key encoding
///
/// We often rely on the RocksDB's unsurprising ability to efficiently list entries sorted
/// lexicographically by key. For this reason, our byte-level encoding of certain keys (e.g.
/// [`StateVersion`]) needs to reflect the business-level ordering of the represented concept (i.e.
/// since state versions grow, the "last" state version must have a lexicographically greatest key,
/// which means that we need to use a constant-length big-endian integer encoding).
///
/// ## Use of `Cf::NAME`
///
/// The `NAME` constants defined by `*Cf` structs (and referenced below) are used as database column
/// family names. Any change would effectively mean a ledger wipe. For this reason, we choose to
/// define them explicitly, rather than rely on derivations from type names which may change.
///
/// ## Ordering
///
/// The order of the list is not significant.
const ALL_STATE_MANAGER_COLUMN_FAMILIES: [&str; 26] = [
    RawLedgerTransactionsCf::NAME,
    CommittedTransactionIdentifiersCf::NAME,
    TransactionReceiptsCf::NAME,
    LocalTransactionExecutionsCf::NAME,
    IntentHashesCf::NAME,
    NotarizedTransactionHashesCf::NAME,
    LedgerTransactionHashesCf::NAME,
    FinalizedSubintentHashesCf::NAME,
    LedgerProofsCf::NAME,
    EpochLedgerProofsCf::NAME,
    ProtocolUpdateInitLedgerProofsCf::NAME,
    ProtocolUpdateExecutionLedgerProofsCf::NAME,
    SubstatesCf::NAME,
    SubstateNodeAncestryRecordsCf::NAME,
    VertexStoreCf::NAME,
    StateTreeNodesCf::NAME,
    StaleStateTreePartsCf::NAME,
    TransactionAccuTreeSlicesCf::NAME,
    ReceiptAccuTreeSlicesCf::NAME,
    ExtensionsDataCf::NAME,
    AccountChangeStateVersionsCf::NAME,
    ExecutedScenariosCf::NAME,
    LedgerProofsGcProgressCf::NAME,
    AssociatedStateTreeValuesCf::NAME,
    TypeAndCreationIndexedEntitiesCf::NAME,
    BlueprintAndCreationIndexedObjectsCf::NAME,
];

pub type ActualStateManagerDatabase = StateManagerDatabase<DirectRocks>;

/// What one history pruning batch removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryBatchStats {
    pub transactions: u64,
    pub hash_rows: u64,
    pub kept_receipts: u64,
}

impl<'db> Snapshottable<'db> for StateManagerDatabase<DirectRocks> {
    type Snapshot = StateManagerDatabase<SnapshotRocks<'db>>;

    // TODO(potential performance gain): This is the place where we could use a cached snapshot
    // instead of creating a new one. There are a few options: e.g. cache on-demand (after
    // detecting that DB version has grown) or actively hot-swap a snapshot after each batch-write.
    // However, maybe it's not worth optimizing for at all: according to the measurements from
    // RocksDB authors (https://github.com/facebook/rocksdb/issues/5083), rapid snapshotting *can*
    // become a performance problem, but only at rates way above our use-cases (i.e. >10K snapshots
    // per second).
    fn snapshot(&'db self) -> Self::Snapshot {
        let StateManagerDatabase { config, rocks } = self;
        StateManagerDatabase {
            config: config.clone(),
            rocks: rocks.snapshot(),
        }
    }
}

/// A RocksDB-backed persistence layer for state manager.
pub struct StateManagerDatabase<R> {
    /// Database config.
    ///
    /// The config is passed during construction, validated, persisted, and effectively immutable
    /// during the state manager's lifetime. This field only acts as a cache.
    config: DatabaseConfig,

    /// Underlying RocksDB instance.
    rocks: R,
}

impl ActualStateManagerDatabase {
    pub fn new(
        root_path: PathBuf,
        config: DatabaseConfig,
        network: &NetworkDefinition,
    ) -> Result<Self, DatabaseConfigValidationError> {
        relocate_write_ahead_logs(&root_path.join("wal"), root_path.as_path());
        let db_opts = tuned_db_options();
        let column_families = column_family_descriptors(&ALL_STATE_MANAGER_COLUMN_FAMILIES);

        let db = DB::open_cf_descriptors(&db_opts, root_path.as_path(), column_families).unwrap();

        if std::env::var("RADIX_RUN_FULL_COMPACTION_ONCE")
            .ok()
            .as_deref()
            == Some("1")
        {
            run_one_shot_recompression(&db, root_path.as_path());
        }

        let state_manager_database = StateManagerDatabase {
            config,
            rocks: DirectRocks { db },
        };

        state_manager_database.validate_and_persist_new_config()?;

        state_manager_database.catchup_account_change_index();
        state_manager_database.restore_december_2023_lost_substates(network);
        state_manager_database.ensure_historical_substate_values();
        state_manager_database.ensure_entity_listing_indices();

        Ok(state_manager_database)
    }

    /// One history pruning batch: deletes the history of the transactions in `[from, to)` and
    /// moves the cursor to `to`, all in one atomic write. A crash leaves either nothing or the
    /// whole batch done, so the pruner resumes from the cursor without repeating or skipping.
    ///
    /// Deleted: raw transactions, identifiers, local executions, both accumulator slices, the
    /// receipts (except `keep_receipts`, the epoch-change receipts the boot's readiness scan
    /// reads), and the hash index rows of exactly these transactions, found from their
    /// identifiers (no table scan). `finalized_subintent_hashes` is tiny, and its rows below `to`
    /// are found by reading it whole. State, proofs and everything at or above `to` are untouched.
    pub fn prune_history_batch(
        &self,
        from: StateVersion,
        to: StateVersion,
        keep_receipts: &[StateVersion],
    ) -> HistoryBatchStats {
        let mut stats = HistoryBatchStats::default();
        let db_context = self.open_rw_context();
        for (version, identifiers) in db_context
            .cf(CommittedTransactionIdentifiersCf)
            .iterate_from(&from, Direction::Forward)
        {
            if version >= to {
                break;
            }
            stats.transactions += 1;
            let hashes = &identifiers.transaction_hashes;
            if let Some(user) = hashes.as_user() {
                db_context
                    .cf(IntentHashesCf)
                    .delete(&user.transaction_intent_hash);
                db_context
                    .cf(NotarizedTransactionHashesCf)
                    .delete(&user.notarized_transaction_hash);
                stats.hash_rows += 2;
            }
            db_context
                .cf(LedgerTransactionHashesCf)
                .delete(&hashes.ledger_transaction_hash);
            stats.hash_rows += 1;
        }
        // Hash-keyed, so not iterable in order through the typed API: read raw, whole (it is
        // tiny), and delete the rows of finalized subintents below `to`.
        let subintents = self
            .rocks
            .cf_handle(<FinalizedSubintentHashesCf as TypedCf>::NAME);
        for (key, value) in self.rocks.iterator_cf(subintents, IteratorMode::Start) {
            let below = <[u8; 8]>::try_from(value.as_ref())
                .is_ok_and(|be| u64::from_be_bytes(be) < to.number());
            if let (true, Ok(hash)) = (below, <[u8; 32]>::try_from(key.as_ref())) {
                db_context
                    .cf(FinalizedSubintentHashesCf)
                    .delete(&SubintentHash(Hash(hash)));
                stats.hash_rows += 1;
            }
        }
        db_context
            .cf(RawLedgerTransactionsCf)
            .delete_range(&from, &to);
        db_context
            .cf(CommittedTransactionIdentifiersCf)
            .delete_range(&from, &to);
        db_context
            .cf(LocalTransactionExecutionsCf)
            .delete_range(&from, &to);
        db_context
            .cf(TransactionAccuTreeSlicesCf)
            .delete_range(&from, &to);
        db_context
            .cf(ReceiptAccuTreeSlicesCf)
            .delete_range(&from, &to);
        // Receipts: deleted around the kept ones.
        let mut start = from;
        for kept in keep_receipts.iter().filter(|v| **v >= from && **v < to) {
            if start < *kept {
                db_context
                    .cf(TransactionReceiptsCf)
                    .delete_range(&start, kept);
            }
            start = kept.next().expect("state version overflow");
            stats.kept_receipts += 1;
        }
        if start < to {
            db_context
                .cf(TransactionReceiptsCf)
                .delete_range(&start, &to);
        }
        db_context.cf(ExtensionsDataCf).put(
            &ExtensionsDataKey::HistoryPruningProgress,
            &to.number().to_be_bytes().to_vec(),
        );
        stats
    }

    /// Creates a readonly [`StateManagerDatabase`] that allows only reading from the store, while
    /// some other process is writing to it.
    ///
    /// This is required for the [`ledger-tools`] CLI tool which only reads data from the database
    /// and does not write anything to it. Without this constructor, if [`StateManagerDatabase::new`] is
    /// used by the [`ledger-tools`] CLI then it leads to a lock contention as two threads would
    /// want to have a write lock over the database. This provides the [`ledger-tools`] CLI with a
    /// way of making it clear that it only wants read lock and not a write lock.
    ///
    /// [`ledger-tools`]: https://github.com/radixdlt/ledger-tools
    pub fn new_read_only(root_path: PathBuf) -> Self {
        let mut db_opts = Options::default();
        db_opts.create_if_missing(false);
        db_opts.create_missing_column_families(false);

        let column_families: Vec<ColumnFamilyDescriptor> = ALL_STATE_MANAGER_COLUMN_FAMILIES
            .iter()
            .map(|cf| ColumnFamilyDescriptor::new(cf.to_string(), Options::default()))
            .collect();

        let db = DB::open_cf_descriptors_read_only(
            &db_opts,
            root_path.as_path(),
            column_families,
            false,
        )
        .unwrap();

        StateManagerDatabase {
            config: DatabaseConfig {
                enable_local_transaction_execution_index: false,
                enable_account_change_index: false,
                enable_historical_substate_values: false,
                enable_entity_listing_indices: false,
                keep_previous_substate_values: true,
            },
            rocks: DirectRocks { db },
        }
    }

    /// Creates a [`StateManagerDatabase`] as a secondary instance which may catch up with the
    /// primary.
    pub fn new_as_secondary(
        root_path: PathBuf,
        temp_path: PathBuf,
        column_families: Vec<&str>,
    ) -> Self {
        let mut db_opts = Options::default();
        db_opts.create_if_missing(false);
        db_opts.create_missing_column_families(false);

        let column_families: Vec<ColumnFamilyDescriptor> = column_families
            .iter()
            .map(|cf| ColumnFamilyDescriptor::new(cf.to_string(), Options::default()))
            .collect();

        let db = DB::open_cf_descriptors_as_secondary(
            &db_opts,
            root_path.as_path(),
            temp_path.as_path(),
            column_families,
        )
        .unwrap();

        StateManagerDatabase {
            config: DatabaseConfig {
                enable_local_transaction_execution_index: false,
                enable_account_change_index: false,
                enable_historical_substate_values: false,
                enable_entity_listing_indices: false,
                keep_previous_substate_values: true,
            },
            rocks: DirectRocks { db },
        }
    }

    pub fn try_catchup_with_primary(&self) {
        self.rocks.try_catchup_with_primary();
    }
}

impl<R: ReadableRocks> StateManagerDatabase<R> {
    /// The history pruner's cursor: every transaction below it is pruned. `None` before the
    /// first pruning batch.
    pub fn get_history_pruning_progress(&self) -> Option<StateVersion> {
        self.open_read_context()
            .cf(ExtensionsDataCf)
            .get(&ExtensionsDataKey::HistoryPruningProgress)
            .and_then(|bytes| <[u8; 8]>::try_from(bytes.as_slice()).ok())
            .map(|be| StateVersion::of(u64::from_be_bytes(be)))
    }

    /// Starts a read-only interaction with the DB through per-CF type-safe APIs.
    fn open_read_context(&self) -> TypedDbContext<'_, R, NoWriteSupport> {
        TypedDbContext::new(&self.rocks, NoWriteSupport)
    }
}

impl<R: WriteableRocks> StateManagerDatabase<R> {
    /// Starts a read/buffered-write interaction with the DB through per-CF type-safe APIs.
    fn open_rw_context(&self) -> TypedDbContext<'_, R, BufferedWriteSupport<'_, R>> {
        TypedDbContext::new(&self.rocks, BufferedWriteSupport::new(&self.rocks))
    }
}

impl<R: WriteableRocks> StateManagerDatabase<R> {
    fn validate_and_persist_new_config(&self) -> Result<(), DatabaseConfigValidationError> {
        let stored_config_state = self.read_config_state();
        self.config.validate(&stored_config_state)?;
        self.write_config();
        Ok(())
    }

    fn read_config_state(&self) -> DatabaseConfigState {
        let db_context = self.open_read_context();
        let extension_data_cf = db_context.cf(ExtensionsDataCf);
        let account_change_index_enabled = extension_data_cf
            .get(&ExtensionsDataKey::AccountChangeIndexEnabled)
            .map(|bytes| scrypto_decode::<bool>(&bytes).unwrap());
        let local_transaction_execution_index_enabled = extension_data_cf
            .get(&ExtensionsDataKey::LocalTransactionExecutionIndexEnabled)
            .map(|bytes| scrypto_decode::<bool>(&bytes).unwrap());
        DatabaseConfigState {
            account_change_index_enabled,
            local_transaction_execution_index_enabled,
        }
    }

    fn write_config(&self) {
        let db_context = self.open_rw_context();
        let extension_data_cf = db_context.cf(ExtensionsDataCf);
        extension_data_cf.put(
            &ExtensionsDataKey::AccountChangeIndexEnabled,
            &scrypto_encode(&self.config.enable_account_change_index).unwrap(),
        );
        extension_data_cf.put(
            &ExtensionsDataKey::LocalTransactionExecutionIndexEnabled,
            &scrypto_encode(&self.config.enable_local_transaction_execution_index).unwrap(),
        );
        // Note: the remaining `DatabaseConfig::enable_historical_substate_values` is recorded under
        // `ExtensionsDataKey::StateTreeAssociatedValuesStatus` by the "initialize values"
        // logic, after populating the actual values - so that it correctly handles unexpected
        // Node's restarts.
    }
}

impl<R: WriteableRocks> StateManagerDatabase<R> {
    /// Ensures that the database structures related to historical Substate values are initialized
    /// properly, according to the database configuration.
    ///
    /// Most notably: if the historical state feature becomes enabled, this method runs the
    /// [`Self::populate_state_tree_associated_substate_values()`] initialization and records its
    /// success afterwards. With this approach, the lengthy backfill is tolerant to the Node's
    /// restarts (i.e. it will simply be re-run).
    fn ensure_historical_substate_values(&self) {
        let db_context = self.open_rw_context();
        let extension_data_cf = db_context.cf(ExtensionsDataCf);
        let status = extension_data_cf
            .get(&ExtensionsDataKey::StateTreeAssociatedValuesStatus)
            .map(|bytes| {
                scrypto_decode_with_nice_error::<VersionedStateTreeAssociatedValuesStatus>(&bytes)
                    .unwrap()
                    .fully_update_and_into_latest_version()
            });

        if self.config.enable_historical_substate_values {
            if let Some(status) = status {
                info!("Historical Substate values enabled since {:?}", status);
            } else {
                let current_version = self.max_state_version();
                info!(
                    "Enabling historical Substate values at {:?}",
                    current_version
                );
                self.populate_state_tree_associated_substate_values(current_version);
                let status = StateTreeAssociatedValuesStatusV1 {
                    historical_substate_values_available_from: current_version,
                };
                extension_data_cf.put(
                    &ExtensionsDataKey::StateTreeAssociatedValuesStatus,
                    &scrypto_encode(&VersionedStateTreeAssociatedValuesStatus::from(status))
                        .unwrap(),
                );
            }
        } else {
            if let Some(status) = status {
                info!(
                    "Disabling historical Substate values (were available from {:?})",
                    status.historical_substate_values_available_from
                );
                extension_data_cf.delete(&ExtensionsDataKey::StateTreeAssociatedValuesStatus);
            } else {
                info!("Historical Substate values remain disabled");
            }
            // The line below wipes the entire historical values table, which may rise questions:
            //
            // - Why do we even need to wipe it?
            //   In theory, the associated values could be automatically, gradually deleted by
            //   the GC process (by simply catching up to the current state version). However, the
            //   GC is not "free" (i.e. it performs no-op delete operations), so we prefer to
            //   actually skip it if the history feature is disabled. Thus, we also have to clear
            //   the leftovers when we disable the history here.
            //
            // - So could we only wipe when we actually switch from "enabled" to "disabled"?
            //   If we only considered happy-paths - yes. But we also want to handle the situation
            //   where the backfill (i.e. `populate_state_tree_associated_substate_values()`) is
            //   interrupted, and then the Node is restarted with the history disabled. In such
            //   case, the history was never really enabled (since the backfill did not finish!),
            //   so it remains disabled, and yet we have that backfill's partial results persisted
            //   in the DB (unreachable, yet never GCed). It is cheap enough to simply ensure that
            //   this table is empty on every history-disabled boot-up.
            db_context.cf(AssociatedStateTreeValuesCf).delete_all();
        }
    }

    /// Traverses the entire state hash tree at the given version (which necessarily must be the
    /// current version) and populates [`AssociatedStateTreeValuesCf`] for all the Substate
    /// leaf keys, using values from the [`SubstateDatabase`].
    ///
    /// The writing is implemented in byte-size-driven batches (since Substates' sizes vary a lot).
    fn populate_state_tree_associated_substate_values(&self, current_version: StateVersion) {
        const SUBSTATE_BATCH_BYTE_SIZE: usize = 50 * 1024 * 1024; // arbitrary 50 MB work chunks

        let db_context = self.open_rw_context();
        let associated_values_cf = db_context.cf(AssociatedStateTreeValuesCf);
        let substate_database = StateTreeBasedSubstateDatabase::new(self, current_version);
        let substate_leaf_keys = substate_database.iter_substate_leaf_keys();
        for (tree_node_key, (partition_key, sort_key)) in substate_leaf_keys {
            let value = self
                .get_raw_substate_by_db_key(&partition_key, &sort_key)
                .expect("substate value referenced by hash tree does not exist");
            associated_values_cf.put(&tree_node_key, &value);
            if db_context.buffered_data_size() >= SUBSTATE_BATCH_BYTE_SIZE {
                db_context.flush();
                info!(
                    "Populated historical values up to tree node key {} (Substate key {:?}:{:?})",
                    tree_node_key.nibble_path(),
                    SpreadPrefixKeyMapper::from_db_partition_key(&partition_key),
                    hex::encode(&sort_key.0),
                );
            }
        }
        info!("Finished capturing all current Substate values as historical");
    }
}

impl<R: ReadableRocks> StateManagerDatabase<R> {
    /// The validated enactment cache of signalled-readiness protocol updates; empty when absent
    /// or unreadable (it is then simply rebuilt).
    pub fn get_protocol_update_readiness_cache(&self) -> IndexMap<Hash, StateVersion> {
        self.open_read_context()
            .cf(ExtensionsDataCf)
            .get(&ExtensionsDataKey::ProtocolUpdateReadinessCache)
            .and_then(|bytes| scrypto_decode::<IndexMap<Hash, StateVersion>>(&bytes).ok())
            .unwrap_or_default()
    }
}

impl<R: WriteableRocks> StateManagerDatabase<R> {
    /// Writes raw bytes under an extension key (tests only: to simulate a damaged value).
    #[cfg(test)]
    pub fn put_raw_extension_data_for_test(&self, key: &ExtensionsDataKey, bytes: &[u8]) {
        self.open_rw_context()
            .cf(ExtensionsDataCf)
            .put(key, &bytes.to_vec());
    }

    /// Replaces the validated enactment cache (see [`Self::get_protocol_update_readiness_cache`]).
    pub fn put_protocol_update_readiness_cache(&self, cache: &IndexMap<Hash, StateVersion>) {
        let db_context = self.open_rw_context();
        db_context.cf(ExtensionsDataCf).put(
            &ExtensionsDataKey::ProtocolUpdateReadinessCache,
            &scrypto_encode(cache).expect("an index map of hashes and versions encodes"),
        );
        db_context.flush();
    }
}

impl<R: ReadableRocks> ConfigurableDatabase for StateManagerDatabase<R> {
    fn is_account_change_index_enabled(&self) -> bool {
        self.config.enable_account_change_index
    }

    fn is_local_transaction_execution_index_enabled(&self) -> bool {
        self.config.enable_local_transaction_execution_index
    }

    fn are_entity_listing_indices_enabled(&self) -> bool {
        self.config.enable_entity_listing_indices
    }

    fn is_state_history_enabled(&self) -> bool {
        self.config.enable_historical_substate_values
    }

    fn get_first_stored_historical_state_version(&self) -> StateVersion {
        self.open_read_context()
            .cf(ExtensionsDataCf)
            .get(&ExtensionsDataKey::StateTreeAssociatedValuesStatus)
            .map(|bytes| {
                scrypto_decode_with_nice_error::<VersionedStateTreeAssociatedValuesStatus>(&bytes)
                    .unwrap()
                    .fully_update_and_into_latest_version()
            })
            .expect("state history feature metadata not found")
            .historical_substate_values_available_from
    }
}

impl MeasurableDatabase for ActualStateManagerDatabase {
    fn get_data_volume_statistics(&self) -> Vec<CategoryDbVolumeStatistic> {
        let mut statistics = ALL_STATE_MANAGER_COLUMN_FAMILIES
            .iter()
            .map(|cf_name| {
                (
                    cf_name.to_string(),
                    CategoryDbVolumeStatistic::zero(cf_name.to_string()),
                )
            })
            .collect::<IndexMap<_, _>>();
        let live_files = self.rocks.db.live_files().unwrap_or_else(|err| {
            warn!("could not get DB live files; returning 0: {:?}", err);
            Vec::new()
        });

        for live_file in live_files {
            let Some(statistic) = statistics.get_mut(&live_file.column_family_name) else {
                warn!("LiveFile of unknown column family: {:?}", live_file);
                continue;
            };
            statistic.add_sst_summary(
                live_file.num_entries,
                live_file.num_deletions,
                live_file.size,
                live_file.level,
            );
        }
        statistics.into_values().collect()
    }

    fn count_entries(&self, category_name: &str) -> usize {
        self.rocks
            .iterator_cf(self.rocks.cf_handle(category_name), IteratorMode::Start)
            .count()
    }
}

impl<R: WriteableRocks> CommitStore for StateManagerDatabase<R> {
    fn commit(&self, commit_bundle: CommitBundle) {
        let db_context = self.open_rw_context();

        // Check for duplicate intent/payload hashes in the commit request
        let mut user_transactions_count = 0;
        let mut processed_intent_hashes = HashSet::new();
        let transactions_count = commit_bundle.transactions.len();
        let mut processed_ledger_transaction_hashes = HashSet::new();

        let commit_ledger_header = &commit_bundle.proof.ledger_header;
        let commit_state_version = commit_ledger_header.state_version;

        for transaction_bundle in commit_bundle.transactions {
            let hashes = &transaction_bundle.identifiers.transaction_hashes;
            if let Some(user_hashes) = hashes.as_user() {
                processed_intent_hashes.insert(user_hashes.transaction_intent_hash);
                user_transactions_count += 1;
            }
            processed_ledger_transaction_hashes.insert(hashes.ledger_transaction_hash);
            self.add_transaction_to_write_batch(&db_context, transaction_bundle);
        }

        if processed_intent_hashes.len() != user_transactions_count {
            panic!("Commit request contains duplicate intent hashes");
        }

        if processed_ledger_transaction_hashes.len() != transactions_count {
            panic!("Commit request contains duplicate ledger transaction hashes");
        }

        db_context
            .cf(LedgerProofsCf)
            .put(&commit_state_version, &commit_bundle.proof);

        if let Some(next_epoch) = &commit_ledger_header.next_epoch {
            db_context
                .cf(EpochLedgerProofsCf)
                .put(&next_epoch.epoch, &commit_bundle.proof);
        }

        if commit_ledger_header.next_protocol_version.is_some() {
            db_context
                .cf(ProtocolUpdateInitLedgerProofsCf)
                .put(&commit_state_version, &commit_bundle.proof);
        }

        if let LedgerProofOrigin::ProtocolUpdate { .. } = &commit_bundle.proof.origin {
            db_context
                .cf(ProtocolUpdateExecutionLedgerProofsCf)
                .put(&commit_state_version, &commit_bundle.proof);
        }

        let substates_cf = db_context.cf(SubstatesCf);
        for (node_key, node_updates) in &commit_bundle.substate_store_update.updates.node_updates {
            for (partition_num, partition_updates) in &node_updates.partition_updates {
                let partition_key = DbPartitionKey {
                    node_key: node_key.clone(),
                    partition_num: *partition_num,
                };
                match partition_updates {
                    PartitionDatabaseUpdates::Delta { substate_updates } => {
                        for (sort_key, update) in substate_updates {
                            let substate_key = (partition_key.clone(), sort_key.clone());
                            match update {
                                DatabaseUpdate::Set(substate_value) => {
                                    substates_cf.put(&substate_key, substate_value);
                                }
                                DatabaseUpdate::Delete => {
                                    substates_cf.delete(&substate_key);
                                }
                            }
                        }
                    }
                    PartitionDatabaseUpdates::Reset {
                        new_substate_values,
                    } => {
                        substates_cf.delete_group(&partition_key);
                        for (sort_key, value) in new_substate_values {
                            substates_cf.put(&(partition_key.clone(), sort_key.clone()), value);
                        }
                    }
                }
            }
        }

        if let Some(vertex_store) = commit_bundle.vertex_store {
            db_context.cf(VertexStoreCf).put(&(), &vertex_store);
        }

        let state_tree_update = commit_bundle.state_tree_update;
        for (key, node) in state_tree_update.new_nodes {
            db_context.cf(StateTreeNodesCf).put(&key, &node);
        }
        for (version, stale_parts) in state_tree_update.stale_tree_parts_at_state_version {
            db_context
                .cf(StaleStateTreePartsCf)
                .put(&version, &stale_parts);
        }

        for (node_ids, record) in commit_bundle.new_substate_node_ancestry_records {
            for node_id in node_ids {
                db_context
                    .cf(SubstateNodeAncestryRecordsCf)
                    .put(&node_id, &record);
            }
        }

        if self.config.enable_historical_substate_values {
            let associated_values_cf = db_context.cf(AssociatedStateTreeValuesCf);
            for association in commit_bundle.new_leaf_substate_keys {
                associated_values_cf.put(&association.tree_node_key, &association.substate_value);
            }
        }

        db_context
            .cf(TransactionAccuTreeSlicesCf)
            .put(&commit_state_version, &commit_bundle.transaction_tree_slice);
        db_context
            .cf(ReceiptAccuTreeSlicesCf)
            .put(&commit_state_version, &commit_bundle.receipt_tree_slice);
    }
}

impl<R: WriteableRocks> StateManagerDatabase<R> {
    fn add_transaction_to_write_batch(
        &self,
        db_context: &TypedDbContext<R, BufferedWriteSupport<R>>,
        transaction_bundle: CommittedTransactionBundle,
    ) {
        if self.is_account_change_index_enabled() {
            self.batch_update_account_change_index_from_committed_transaction(
                db_context,
                &transaction_bundle,
            );
        }

        if self.config.enable_entity_listing_indices {
            self.batch_update_entity_listing_indices(
                db_context,
                transaction_bundle.state_version,
                &transaction_bundle
                    .receipt
                    .on_ledger
                    .state_changes
                    .substate_level_changes,
            );
            db_context.cf(ExtensionsDataCf).put(
                &ExtensionsDataKey::EntityListingIndicesLastProcessedStateVersion,
                &transaction_bundle.state_version.to_be_bytes().to_vec(),
            );
        }

        let CommittedTransactionBundle {
            state_version,
            raw,
            receipt,
            identifiers,
        } = transaction_bundle;
        let ledger_transaction_hash = identifiers.transaction_hashes.ledger_transaction_hash;

        // TEMPORARY until this is handled in the engine: we store both an intent lookup and the transaction itself
        if let Some(UserTransactionHashes {
            transaction_intent_hash,
            notarized_transaction_hash,
            ..
        }) = identifiers.transaction_hashes.as_user().as_ref()
        {
            /* For user transactions we only need to check for duplicate intent hashes to know
            that user payload hash and ledger payload hash are also unique. */

            let maybe_existing_state_version =
                db_context.cf(IntentHashesCf).get(transaction_intent_hash);
            if let Some(existing_state_version) = maybe_existing_state_version {
                panic!(
                    "Attempted to save intent hash {:?} which already exists at state version {:?}",
                    transaction_intent_hash, existing_state_version
                );
            }

            db_context
                .cf(IntentHashesCf)
                .put(transaction_intent_hash, &state_version);
            db_context
                .cf(NotarizedTransactionHashesCf)
                .put(notarized_transaction_hash, &state_version);
        } else {
            let maybe_existing_state_version = db_context
                .cf(LedgerTransactionHashesCf)
                .get(&ledger_transaction_hash);
            if let Some(existing_state_version) = maybe_existing_state_version {
                panic!(
                    "Attempted to save ledger transaction hash {:?} which already exists at state version {:?}",
                    ledger_transaction_hash,
                    existing_state_version
                );
            }
        }

        db_context
            .cf(LedgerTransactionHashesCf)
            .put(&ledger_transaction_hash, &state_version);
        db_context
            .cf(RawLedgerTransactionsCf)
            .put(&state_version, &raw);
        db_context
            .cf(CommittedTransactionIdentifiersCf)
            .put(&state_version, &identifiers);

        let mut on_ledger_receipt = receipt.on_ledger;
        if !self.config.keep_previous_substate_values {
            for (_, action) in on_ledger_receipt
                .state_changes
                .substate_level_changes
                .iter_mut()
            {
                if let SubstateChangeAction::Update { previous, .. } = action {
                    previous.clear();
                }
            }
        }
        db_context
            .cf(TransactionReceiptsCf)
            .put(&state_version, &on_ledger_receipt);

        for nullification in &receipt.local_execution.nullifications {
            let Nullification::Intent { intent_hash, .. } = nullification;
            match intent_hash {
                IntentHash::Transaction { .. } => {} // Already handled
                IntentHash::Subintent(subintent_hash) => {
                    db_context
                        .cf(FinalizedSubintentHashesCf)
                        .put(subintent_hash, &state_version);
                }
            }
        }

        if self.is_local_transaction_execution_index_enabled() {
            db_context
                .cf(LocalTransactionExecutionsCf)
                .put(&state_version, &receipt.local_execution);
        }
    }
}

impl<R: WriteableRocks> ExecutedScenarioStore for StateManagerDatabase<R> {
    fn put_next_scenario(&self, scenario: ExecutedScenario) {
        let db_context = self.open_rw_context();
        let scenarios_cf = db_context.cf(ExecutedScenariosCf);
        let next_sequence_number = scenarios_cf
            .get_last_key()
            .map(|last_number| last_number.checked_add(1).expect("cannot auto-increment"))
            .unwrap_or_default();
        scenarios_cf.put(&next_sequence_number, &scenario);
    }

    fn list_all_scenarios(&self) -> Vec<(ScenarioSequenceNumber, ExecutedScenario)> {
        self.open_read_context()
            .cf(ExecutedScenariosCf)
            .iterate(Direction::Forward)
            .collect()
    }
}

pub struct RocksDBCommittedTransactionBundleIterator<'r> {
    state_version: StateVersion,
    txns_iter: Box<dyn Iterator<Item = (StateVersion, RawLedgerTransaction)> + 'r>,
    ledger_receipts_iter: Box<dyn Iterator<Item = (StateVersion, LedgerTransactionReceipt)> + 'r>,
    local_executions_iter: Box<dyn Iterator<Item = (StateVersion, LocalTransactionExecution)> + 'r>,
    identifiers_iter:
        Box<dyn Iterator<Item = (StateVersion, CommittedTransactionIdentifiers)> + 'r>,
}

impl<'r> RocksDBCommittedTransactionBundleIterator<'r> {
    fn new<R: ReadableRocks, W: WriteSupport>(
        from_state_version: StateVersion,
        db_context: TypedDbContext<'r, R, W>,
    ) -> Self {
        Self {
            state_version: from_state_version,
            txns_iter: db_context
                .cf(RawLedgerTransactionsCf)
                .iterate_from(&from_state_version, Direction::Forward),
            ledger_receipts_iter: db_context
                .cf(TransactionReceiptsCf)
                .iterate_from(&from_state_version, Direction::Forward),
            local_executions_iter: db_context
                .cf(LocalTransactionExecutionsCf)
                .iterate_from(&from_state_version, Direction::Forward),
            identifiers_iter: db_context
                .cf(CommittedTransactionIdentifiersCf)
                .iterate_from(&from_state_version, Direction::Forward),
        }
    }
}

impl<'r> Iterator for RocksDBCommittedTransactionBundleIterator<'r> {
    type Item = CommittedTransactionBundle;

    fn next(&mut self) -> Option<Self::Item> {
        let (txn_version, txn) = self.txns_iter.next()?;

        let (ledger_receipt_version, ledger_receipt) = self
            .ledger_receipts_iter
            .next()
            .expect("missing ledger receipt");
        let (local_execution_version, local_execution) = self
            .local_executions_iter
            .next()
            .expect("missing local transaction execution");
        let (identifiers_version, identifiers) = self
            .identifiers_iter
            .next()
            .expect("missing transaction identifiers");

        let current_state_version = self.state_version;
        for (other_row_description, other_row_version) in [
            ("transaction version", txn_version),
            ("ledger receipt version", ledger_receipt_version),
            ("local execution version", local_execution_version),
            ("identifiers version", identifiers_version),
        ] {
            if other_row_version != current_state_version {
                panic!("DB inconsistency! {other_row_description} ({other_row_version}) doesn't match expected state version ({current_state_version})");
            }
        }

        self.state_version = self
            .state_version
            .next()
            .expect("Invalid next state version!");

        Some(CommittedTransactionBundle {
            state_version: current_state_version,
            raw: txn,
            receipt: LocalTransactionReceipt {
                on_ledger: ledger_receipt,
                local_execution,
            },
            identifiers,
        })
    }
}

/// Walks raw transactions, on-ledger receipts and identifiers in step (N10a). Stops after the first
/// inconsistency it reports.
pub struct RocksDBLedgerTransactionBundleIterator<'r> {
    state_version: StateVersion,
    failed: bool,
    txns_iter: Box<dyn Iterator<Item = (StateVersion, RawLedgerTransaction)> + 'r>,
    ledger_receipts_iter: Box<dyn Iterator<Item = (StateVersion, LedgerTransactionReceipt)> + 'r>,
    identifiers_iter:
        Box<dyn Iterator<Item = (StateVersion, CommittedTransactionIdentifiers)> + 'r>,
}

impl<'r> RocksDBLedgerTransactionBundleIterator<'r> {
    fn new<R: ReadableRocks, W: WriteSupport>(
        from_state_version: StateVersion,
        db_context: TypedDbContext<'r, R, W>,
    ) -> Self {
        Self {
            state_version: from_state_version,
            failed: false,
            txns_iter: db_context
                .cf(RawLedgerTransactionsCf)
                .iterate_from(&from_state_version, Direction::Forward),
            ledger_receipts_iter: db_context
                .cf(TransactionReceiptsCf)
                .iterate_from(&from_state_version, Direction::Forward),
            identifiers_iter: db_context
                .cf(CommittedTransactionIdentifiersCf)
                .iterate_from(&from_state_version, Direction::Forward),
        }
    }

    fn inconsistency(
        &mut self,
        column: &'static str,
        found: Option<StateVersion>,
    ) -> Option<Result<LedgerTransactionBundle, StoreInconsistency>> {
        self.failed = true;
        Some(Err(StoreInconsistency {
            expected_state_version: self.state_version,
            column,
            found_state_version: found,
        }))
    }
}

impl<'r> Iterator for RocksDBLedgerTransactionBundleIterator<'r> {
    type Item = Result<LedgerTransactionBundle, StoreInconsistency>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        let expected = self.state_version;
        let (txn_version, raw) = self.txns_iter.next()?;
        if txn_version != expected {
            return self.inconsistency(RawLedgerTransactionsCf::NAME, Some(txn_version));
        }
        let ledger_receipt = match self.ledger_receipts_iter.next() {
            Some((version, receipt)) if version == expected => receipt,
            other => return self.inconsistency(TransactionReceiptsCf::NAME, other.map(|(v, _)| v)),
        };
        let identifiers = match self.identifiers_iter.next() {
            Some((version, identifiers)) if version == expected => identifiers,
            other => {
                return self.inconsistency(
                    CommittedTransactionIdentifiersCf::NAME,
                    other.map(|(v, _)| v),
                )
            }
        };
        match expected.next() {
            Ok(next) => self.state_version = next,
            Err(_) => self.failed = true,
        }
        Some(Ok(LedgerTransactionBundle {
            state_version: expected,
            raw,
            ledger_receipt,
            identifiers,
        }))
    }
}

impl<R: ReadableRocks> IterableTransactionStore for StateManagerDatabase<R> {
    fn get_first_stored_transaction_version(&self) -> Option<StateVersion> {
        // From the pruner's cursor on: a search from the start walks over every row it deleted
        // that RocksDB has not compacted away yet.
        let pruned_to = self
            .get_history_pruning_progress()
            .unwrap_or_else(StateVersion::pre_genesis);
        self.open_read_context()
            .cf(RawLedgerTransactionsCf)
            .iterate_from(&pruned_to, Direction::Forward)
            .next()
            .map(|(version, _)| version)
    }

    fn get_ledger_transaction_bundle_iter(
        &self,
        from_state_version: StateVersion,
    ) -> Box<dyn Iterator<Item = Result<LedgerTransactionBundle, StoreInconsistency>> + '_> {
        Box::new(RocksDBLedgerTransactionBundleIterator::new(
            from_state_version,
            self.open_read_context(),
        ))
    }

    fn get_committed_transaction_bundle_iter(
        &self,
        from_state_version: StateVersion,
    ) -> Box<dyn Iterator<Item = CommittedTransactionBundle> + '_> {
        // This should not happen. This interface should be used after checking (e.g. `core-api-server/src/core-api/handlers/`).
        // However, with or without this debug_assert there would still be a panic if LocalTransactionExecution is missing.
        debug_assert!(self.is_local_transaction_execution_index_enabled());

        Box::new(RocksDBCommittedTransactionBundleIterator::new(
            from_state_version,
            self.open_read_context(),
        ))
    }
}

impl<R: ReadableRocks> QueryableTransactionStore for StateManagerDatabase<R> {
    fn get_committed_transaction(
        &self,
        state_version: StateVersion,
    ) -> Option<RawLedgerTransaction> {
        self.open_read_context()
            .cf(RawLedgerTransactionsCf)
            .get(&state_version)
    }

    fn get_committed_transaction_identifiers(
        &self,
        state_version: StateVersion,
    ) -> Option<CommittedTransactionIdentifiers> {
        self.open_read_context()
            .cf(CommittedTransactionIdentifiersCf)
            .get(&state_version)
    }

    fn get_committed_ledger_transaction_receipt(
        &self,
        state_version: StateVersion,
    ) -> Option<LedgerTransactionReceipt> {
        self.open_read_context()
            .cf(TransactionReceiptsCf)
            .get(&state_version)
    }

    fn get_committed_local_transaction_execution(
        &self,
        state_version: StateVersion,
    ) -> Option<LocalTransactionExecution> {
        self.open_read_context()
            .cf(LocalTransactionExecutionsCf)
            .get(&state_version)
    }

    fn get_committed_local_transaction_receipt(
        &self,
        state_version: StateVersion,
    ) -> Option<LocalTransactionReceipt> {
        let ledger_transaction_receipt =
            self.get_committed_ledger_transaction_receipt(state_version);
        let local_transaction_execution =
            self.get_committed_local_transaction_execution(state_version);
        match (ledger_transaction_receipt, local_transaction_execution) {
            (Some(on_ledger), Some(local_execution)) => Some(LocalTransactionReceipt {
                on_ledger,
                local_execution,
            }),
            (None, Some(_)) => panic!("missing ledger receipt at state version {state_version}"),
            (Some(_), None) => {
                if self.is_local_transaction_execution_index_enabled() {
                    panic!("missing local execution at state version {state_version}")
                }
                None
            }
            (None, None) => None,
        }
    }
}

impl<R: ReadableRocks> TransactionIndex<&TransactionIntentHash> for StateManagerDatabase<R> {
    fn get_txn_state_version_by_identifier(
        &self,
        intent_hash: &TransactionIntentHash,
    ) -> Option<StateVersion> {
        self.open_read_context().cf(IntentHashesCf).get(intent_hash)
    }
}

impl<R: ReadableRocks> TransactionIndex<&NotarizedTransactionHash> for StateManagerDatabase<R> {
    fn get_txn_state_version_by_identifier(
        &self,
        notarized_transaction_hash: &NotarizedTransactionHash,
    ) -> Option<StateVersion> {
        self.open_read_context()
            .cf(NotarizedTransactionHashesCf)
            .get(notarized_transaction_hash)
    }
}

impl<R: ReadableRocks> TransactionIndex<&LedgerTransactionHash> for StateManagerDatabase<R> {
    fn get_txn_state_version_by_identifier(
        &self,
        ledger_transaction_hash: &LedgerTransactionHash,
    ) -> Option<StateVersion> {
        self.open_read_context()
            .cf(LedgerTransactionHashesCf)
            .get(ledger_transaction_hash)
    }
}

impl<R: ReadableRocks> TransactionIdentifierLoader for StateManagerDatabase<R> {
    fn get_top_transaction_identifiers(
        &self,
    ) -> Option<(StateVersion, CommittedTransactionIdentifiers)> {
        self.open_read_context()
            .cf(CommittedTransactionIdentifiersCf)
            .get_last()
    }
}

impl<R: ReadableRocks> IterableProofStore for StateManagerDatabase<R> {
    fn get_proof_iter(
        &self,
        from_state_version: StateVersion,
    ) -> Box<dyn Iterator<Item = LedgerProof> + '_> {
        Box::new(
            self.open_read_context()
                .cf(LedgerProofsCf)
                .iterate_from(&from_state_version, Direction::Forward)
                .map(|(_, proof)| proof),
        )
    }

    fn get_next_epoch_proof_iter(
        &self,
        from_epoch: Epoch,
    ) -> Box<dyn Iterator<Item = LedgerProof> + '_> {
        Box::new(
            self.open_read_context()
                .cf(EpochLedgerProofsCf)
                .iterate_from(&from_epoch, Direction::Forward)
                .map(|(_, proof)| proof),
        )
    }

    fn get_protocol_update_init_proof_iter(
        &self,
        from_state_version: StateVersion,
    ) -> Box<dyn Iterator<Item = LedgerProof> + '_> {
        Box::new(
            self.open_read_context()
                .cf(ProtocolUpdateInitLedgerProofsCf)
                .iterate_from(&from_state_version, Direction::Forward)
                .map(|(_, proof)| proof),
        )
    }

    fn get_protocol_update_execution_proof_iter(
        &self,
        from_state_version: StateVersion,
    ) -> Box<dyn Iterator<Item = LedgerProof> + '_> {
        Box::new(
            self.open_read_context()
                .cf(ProtocolUpdateExecutionLedgerProofsCf)
                .iterate_from(&from_state_version, Direction::Forward)
                .map(|(_, proof)| proof),
        )
    }
}

impl<R: ReadableRocks> QueryableProofStore for StateManagerDatabase<R> {
    fn max_state_version(&self) -> StateVersion {
        self.open_read_context()
            .cf(RawLedgerTransactionsCf)
            .get_last_key()
            .unwrap_or(StateVersion::pre_genesis())
    }

    fn get_syncable_txns_and_proof(
        &self,
        start_state_version_inclusive: StateVersion,
        max_number_of_txns_if_more_than_one_proof: u32,
        max_payload_size_in_bytes: u32,
    ) -> Result<TxnsAndProof, GetSyncableTxnsAndProofError> {
        let mut payload_size_so_far = 0;
        let mut latest_usable_proof: Option<LedgerProof> = None;
        let mut txns = Vec::new();

        let mut proofs_iter = self
            .open_read_context()
            .cf(LedgerProofsCf)
            .iterate_from(&start_state_version_inclusive, Direction::Forward);
        let mut txns_iter = self
            .open_read_context()
            .cf(RawLedgerTransactionsCf)
            .iterate_from(&start_state_version_inclusive, Direction::Forward)
            .peekable();
        // The requested version must be stored: below a pruned node's first transaction (or past
        // the top) there is nothing to serve. Answering at once spares reading a payload's worth
        // of proofs that can never match, and never labels a later transaction as this one. The
        // iterator's own seek tells, so a servable request pays nothing extra. The pre-genesis
        // version holds no transaction by definition; it goes on to the genesis proof and its
        // usual refusal.
        if start_state_version_inclusive != StateVersion::pre_genesis()
            && txns_iter.peek().map(|(version, _)| *version) != Some(start_state_version_inclusive)
        {
            return Err(GetSyncableTxnsAndProofError::NothingToServeAtTheGivenStateVersion);
        }

        // A few flags used to be able to provide an accurate error response
        let mut encountered_protocol_update_proof = None;
        let mut any_consensus_proof_iterated = false;

        'proof_loop: while payload_size_so_far <= max_payload_size_in_bytes
            && txns.len() <= (max_number_of_txns_if_more_than_one_proof as usize)
        {
            // Fetch next proof and see if all txns it includes can fit
            // If they do - add them to the output and update the latest usable proof then continue the iteration
            // If they don't - (sadly) ignore this proof's txns read so far and break the loop
            // If we're out of proofs (or some txns are missing): also break the loop
            match proofs_iter.next() {
                Some((next_proof_state_version, next_proof)) => {
                    // We're not serving any genesis or protocol update transactions.
                    // All nodes should have them hardcoded/configured/generated locally.
                    // Stop iterating the proofs and return whatever txns/proof we have
                    // collected so far (or an empty response).
                    match next_proof.origin {
                        LedgerProofOrigin::ProtocolUpdate { .. } => {
                            encountered_protocol_update_proof = Some(next_proof);
                            break 'proof_loop;
                        }
                        LedgerProofOrigin::Consensus { .. } => {
                            any_consensus_proof_iterated = true;
                        }
                    }

                    let mut payload_size_including_next_proof_txns = payload_size_so_far;
                    let mut next_proof_txns = Vec::new();

                    // It looks convoluted, but really isn't :D
                    // * max_payload_size_in_bytes limit is always enforced
                    // * max_number_of_txns_if_more_than_one_proof limit is skipped
                    //   if there isn't yet any usable proof (so the response may
                    //   contain more than max_number_of_txns_if_more_than_one_proof txns
                    //   if that's what it takes to be able to produce a response at all)
                    'proof_txns_loop: while payload_size_including_next_proof_txns
                        <= max_payload_size_in_bytes
                        && (latest_usable_proof.is_none()
                            || txns.len() + next_proof_txns.len()
                                <= (max_number_of_txns_if_more_than_one_proof as usize))
                    {
                        match txns_iter.next() {
                            Some((next_txn_state_version, next_txn)) => {
                                payload_size_including_next_proof_txns += next_txn.len() as u32;
                                next_proof_txns.push(next_txn);

                                if next_txn_state_version == next_proof_state_version {
                                    // We've reached the last txn under next_proof
                                    break 'proof_txns_loop;
                                }
                            }
                            None => {
                                // A txn must be missing! Log an error as this indicates DB corruption
                                error!("The DB is missing transactions! There is a proof at state version {} but only got {} txns (starting from state version {} inclusive)",
                                    next_proof_state_version, (txns.len() + next_proof_txns.len()), start_state_version_inclusive);
                                // We can still serve a response (return whatever txns/proof we've collected so far)
                                break 'proof_loop;
                            }
                        }
                    }

                    // All txns under next_proof have been processed, once again confirm
                    // that they can all fit in the response (the last txn could have crossed the limit)
                    if payload_size_including_next_proof_txns <= max_payload_size_in_bytes
                        && (latest_usable_proof.is_none()
                            || txns.len() + next_proof_txns.len()
                                <= (max_number_of_txns_if_more_than_one_proof as usize))
                    {
                        // Yup, all good, use next_proof as the result and add its txns
                        let next_proof_is_a_protocol_update =
                            next_proof.ledger_header.next_protocol_version.is_some();
                        let next_proof_is_an_epoch_change =
                            next_proof.ledger_header.next_epoch.is_some();
                        latest_usable_proof = Some(next_proof);
                        txns.append(&mut next_proof_txns);
                        payload_size_so_far = payload_size_including_next_proof_txns;

                        if next_proof_is_a_protocol_update || next_proof_is_an_epoch_change {
                            // Stop if we've reached a protocol update or end of epoch
                            break 'proof_loop;
                        }
                    } else {
                        // We couldn't fit next proof's txns so there's no point in further iteration
                        break 'proof_loop;
                    }
                }
                None => {
                    // No more proofs
                    break 'proof_loop;
                }
            }
        }

        latest_usable_proof
            .map(|proof| TxnsAndProof { txns, proof })
            .ok_or(if any_consensus_proof_iterated {
                // We have iterated at least one valid consensus proof
                // but still were unable to produce a response,
                // so this must have been a limit issue.
                GetSyncableTxnsAndProofError::FailedToPrepareAResponseWithinLimits
            } else {
                // We have not iterated any valid consensus proof.
                // Check if we've broken due to encountering
                // one of the non-Consensus originated proofs.
                if let Some(protocol_update_proof) = encountered_protocol_update_proof {
                    GetSyncableTxnsAndProofError::RefusedToServeProtocolUpdate {
                        refused_proof: Box::new(protocol_update_proof),
                    }
                } else {
                    // We have not iterated any Consensus proof
                    // or any other proof.
                    // So the request must have been ahead of our current ledger.
                    GetSyncableTxnsAndProofError::NothingToServeAtTheGivenStateVersion
                }
            })
    }

    fn get_first_proof(&self) -> Option<LedgerProof> {
        self.open_read_context()
            .cf(LedgerProofsCf)
            .get_first_value()
    }

    fn get_proof(&self, state_version: StateVersion) -> Option<LedgerProof> {
        self.open_read_context()
            .cf(LedgerProofsCf)
            .get(&state_version)
    }

    fn get_post_genesis_epoch_proof(&self) -> Option<LedgerProof> {
        self.open_read_context()
            .cf(EpochLedgerProofsCf)
            .get_first_value()
    }

    fn get_epoch_proof(&self, epoch: Epoch) -> Option<LedgerProof> {
        self.open_read_context().cf(EpochLedgerProofsCf).get(&epoch)
    }

    fn get_latest_proof(&self) -> Option<LedgerProof> {
        self.open_read_context().cf(LedgerProofsCf).get_last_value()
    }

    fn get_latest_epoch_proof(&self) -> Option<LedgerProof> {
        self.open_read_context()
            .cf(EpochLedgerProofsCf)
            .get_last_value()
    }

    fn get_closest_epoch_proof_on_or_before(
        &self,
        state_version: StateVersion,
    ) -> Option<LedgerProof> {
        self.open_read_context()
            .cf(LedgerProofsCf)
            .iterate_from(&state_version, Direction::Reverse)
            .map(|(_, proof)| proof)
            .find(|proof| proof.ledger_header.next_epoch.is_some())
    }

    fn get_latest_protocol_update_init_proof(&self) -> Option<LedgerProof> {
        self.open_read_context()
            .cf(ProtocolUpdateInitLedgerProofsCf)
            .get_last_value()
    }

    fn get_latest_protocol_update_execution_proof(&self) -> Option<LedgerProof> {
        self.open_read_context()
            .cf(ProtocolUpdateExecutionLedgerProofsCf)
            .get_last_value()
    }
}

impl<R: CheckpointableRocks> StateManagerDatabase<R> {
    /// Creates a checkpoint in `path`
    pub fn create_checkpoint(&self, path: String) -> Result<(), String> {
        self.rocks
            .create_checkpoint(PathBuf::from(path))
            .map_err(|err| err.to_string())
    }
}

impl<R: ReadableRocks> SubstateDatabase for StateManagerDatabase<R> {
    fn get_raw_substate_by_db_key(
        &self,
        partition_key: &DbPartitionKey,
        sort_key: &DbSortKey,
    ) -> Option<DbSubstateValue> {
        self.open_read_context()
            .cf(SubstatesCf)
            .get(&(partition_key.clone(), sort_key.clone()))
    }

    fn list_raw_values_from_db_key(
        &self,
        partition_key: &DbPartitionKey,
        from_sort_key: Option<&DbSortKey>,
    ) -> Box<dyn Iterator<Item = PartitionEntry> + '_> {
        let partition_key = partition_key.clone();
        let from_sort_key = from_sort_key.cloned().unwrap_or(DbSortKey(vec![]));
        Box::new(
            self.open_read_context()
                .cf(SubstatesCf)
                .iterate_group_from(&(partition_key.clone(), from_sort_key), Direction::Forward)
                .map(|((_, sort_key), value)| (sort_key, value)),
        )
    }
}

impl<R: ReadableRocks> ListableSubstateDatabase for StateManagerDatabase<R> {
    fn list_partition_keys(&self) -> Box<dyn Iterator<Item = DbPartitionKey> + '_> {
        self.open_read_context()
            .cf(SubstatesCf)
            .iterate_key_groups()
    }
}

impl<R: ReadableRocks> SubstateNodeAncestryStore for StateManagerDatabase<R> {
    fn batch_get_ancestry<'a>(
        &self,
        node_ids: impl IntoIterator<Item = &'a NodeId>,
    ) -> Vec<Option<SubstateNodeAncestryRecord>> {
        self.open_read_context()
            .cf(SubstateNodeAncestryRecordsCf)
            .get_many(Vec::from_iter(node_ids))
    }
}

impl<R: ReadableRocks> ReadableTreeStore for StateManagerDatabase<R> {
    fn get_node(&self, key: &StoredTreeNodeKey) -> Option<TreeNode> {
        self.open_read_context().cf(StateTreeNodesCf).get(key)
    }
}

impl<R: WriteableRocks> StateTreeGcStore for StateManagerDatabase<R> {
    fn get_stale_tree_parts_iter(
        &self,
    ) -> Box<dyn Iterator<Item = (StateVersion, StaleTreeParts)> + '_> {
        self.open_read_context()
            .cf(StaleStateTreePartsCf)
            .iterate(Direction::Forward)
    }

    fn progress_historical_substate_values_availability(&self, available_from: StateVersion) {
        let db_context = self.open_rw_context();
        let extension_data_cf = db_context.cf(ExtensionsDataCf);
        let status = extension_data_cf
            .get(&ExtensionsDataKey::StateTreeAssociatedValuesStatus)
            .map(|bytes| {
                scrypto_decode_with_nice_error::<VersionedStateTreeAssociatedValuesStatus>(&bytes)
                    .unwrap()
                    .fully_update_and_into_latest_version()
            });
        let Some(mut status) = status else {
            // The state history feature is simply not enabled.
            return;
        };
        if available_from <= status.historical_substate_values_available_from {
            // The state history feature was enabled after this state version.
            return;
        }
        status.historical_substate_values_available_from = available_from;
        extension_data_cf.put(
            &ExtensionsDataKey::StateTreeAssociatedValuesStatus,
            &scrypto_encode(&VersionedStateTreeAssociatedValuesStatus::from(status)).unwrap(),
        );
    }

    fn batch_delete_node<'a>(&self, keys: impl IntoIterator<Item = &'a StoredTreeNodeKey>) {
        let db_context = self.open_rw_context();
        let tree_nodes_cf = db_context.cf(StateTreeNodesCf);
        let associated_values_cf = db_context.cf(AssociatedStateTreeValuesCf);
        for key in keys {
            tree_nodes_cf.delete(key);
            if self.config.enable_historical_substate_values {
                // Note: not every key represents a Substate. But majority does, so we simply accept
                // some fraction of no-op deletes here, in the name of simplicity.
                associated_values_cf.delete(key);
            }
        }
    }

    fn delete_stale_tree_parts_up_to_version(&self, to_state_version: StateVersion) {
        self.open_rw_context()
            .cf(StaleStateTreePartsCf)
            .delete_range(&StateVersion::pre_genesis(), &to_state_version);
    }
}

impl<R: WriteableRocks> LedgerProofsGcStore for StateManagerDatabase<R> {
    fn get_progress(&self) -> Option<LedgerProofsGcProgress> {
        self.open_read_context()
            .cf(LedgerProofsGcProgressCf)
            .get(&())
    }

    fn set_progress(&self, progress: LedgerProofsGcProgress) {
        self.open_rw_context()
            .cf(LedgerProofsGcProgressCf)
            .put(&(), &progress);
    }

    fn delete_ledger_proofs_range(&self, from: StateVersion, to: StateVersion) {
        self.open_rw_context()
            .cf(LedgerProofsCf)
            .delete_range(&from, &to);
    }
}

impl<R: ReadableRocks> ReadableAccuTreeStore<StateVersion, TransactionTreeHash>
    for StateManagerDatabase<R>
{
    fn get_tree_slice(
        &self,
        state_version: &StateVersion,
    ) -> Option<TreeSlice<TransactionTreeHash>> {
        self.open_read_context()
            .cf(TransactionAccuTreeSlicesCf)
            .get(state_version)
            .map(|slice| slice.0)
    }
}

impl<R: ReadableRocks> ReadableAccuTreeStore<StateVersion, ReceiptTreeHash>
    for StateManagerDatabase<R>
{
    fn get_tree_slice(&self, state_version: &StateVersion) -> Option<TreeSlice<ReceiptTreeHash>> {
        self.open_read_context()
            .cf(ReceiptAccuTreeSlicesCf)
            .get(state_version)
            .map(|slice| slice.0)
    }
}

impl<R: WriteableRocks> WriteableVertexStore for StateManagerDatabase<R> {
    fn save_vertex_store(&self, blob: VertexStoreBlob) {
        self.open_rw_context().cf(VertexStoreCf).put(&(), &blob)
    }
}

impl<R: ReadableRocks> RecoverableVertexStore for StateManagerDatabase<R> {
    fn get_vertex_store(&self) -> Option<VertexStoreBlob> {
        self.open_read_context().cf(VertexStoreCf).get(&())
    }
}

impl<R: WriteableRocks> StateManagerDatabase<R> {
    fn batch_update_account_change_index_from_receipt(
        &self,
        db_context: &TypedDbContext<R, BufferedWriteSupport<R>>,
        state_version: StateVersion,
        execution: &LocalTransactionExecution,
    ) {
        for address in execution
            .global_balance_summary
            .global_balance_changes
            .keys()
            .filter(|address| address.is_account())
        {
            db_context
                .cf(AccountChangeStateVersionsCf)
                .put(&(*address, state_version), &());
        }
    }

    fn batch_update_account_change_index_from_committed_transaction(
        &self,
        db_context: &TypedDbContext<R, BufferedWriteSupport<R>>,
        transaction_bundle: &CommittedTransactionBundle,
    ) {
        let state_version = transaction_bundle.state_version;
        self.batch_update_account_change_index_from_receipt(
            db_context,
            state_version,
            &transaction_bundle.receipt.local_execution,
        );

        db_context.cf(ExtensionsDataCf).put(
            &ExtensionsDataKey::AccountChangeIndexLastProcessedStateVersion,
            &state_version.to_be_bytes().to_vec(),
        );
    }

    fn update_account_change_index_from_store(
        &self,
        start_state_version_inclusive: StateVersion,
        limit: u64,
    ) -> StateVersion {
        let db_context = self.open_rw_context();
        let mut executions_iter = db_context
            .cf(LocalTransactionExecutionsCf)
            .iterate_from(&start_state_version_inclusive, Direction::Forward);

        let mut last_state_version = start_state_version_inclusive;
        let mut index = 0;
        while index < limit {
            match executions_iter.next() {
                Some((next_execution_state_version, next_execution)) => {
                    let expected_state_version = start_state_version_inclusive
                        .relative(index)
                        .expect("Invalid relative state version!");
                    if expected_state_version != next_execution_state_version {
                        panic!("DB inconsistency! Missing local transaction execution at state version {expected_state_version}");
                    }
                    last_state_version = expected_state_version;
                    self.batch_update_account_change_index_from_receipt(
                        &db_context,
                        last_state_version,
                        &next_execution,
                    );
                    index += 1;
                }
                None => {
                    break;
                }
            }
        }

        db_context.cf(ExtensionsDataCf).put(
            &ExtensionsDataKey::AccountChangeIndexLastProcessedStateVersion,
            &last_state_version.to_be_bytes().to_vec(),
        );

        last_state_version
    }

    fn batch_update_entity_listing_indices(
        &self,
        db_context: &TypedDbContext<R, BufferedWriteSupport<R>>,
        state_version: StateVersion,
        substate_changes: &BySubstate<SubstateChangeAction>,
    ) {
        for (index_within_txn, node_id) in substate_changes.iter_node_ids().enumerate() {
            let type_info_change = substate_changes.get(
                node_id,
                &TYPE_INFO_FIELD_PARTITION,
                &TypeInfoField::TypeInfo.into(),
            );
            let Some(type_info_change) = type_info_change else {
                continue;
            };
            let created_type_info_value = match type_info_change {
                SubstateChangeAction::Create { new } => new,
                SubstateChangeAction::Update { .. } => {
                    // Even if TypeInfo is updated (e.g. its blueprint version bumped), the fields
                    // that we care about (package address and blueprint name) are effectively
                    // immutable - we can thus safely ignore all updates to this substate.
                    continue;
                }
                SubstateChangeAction::Delete { .. } => {
                    panic!(
                        "type info substate should not be deleted: {:?}",
                        type_info_change
                    )
                }
            };
            let type_info =
                scrypto_decode_with_nice_error::<TypeInfoSubstate>(created_type_info_value)
                    .expect("decode type info");

            let entity_type = node_id.entity_type().expect("type of upserted Entity");
            let creation_id = CreationId::new(state_version, index_within_txn);

            match type_info {
                TypeInfoSubstate::Object(object_info) => {
                    let blueprint_id = object_info.blueprint_info.blueprint_id;
                    let BlueprintId {
                        package_address,
                        blueprint_name,
                    } = blueprint_id.clone();
                    db_context.cf(TypeAndCreationIndexedEntitiesCf).put(
                        &(entity_type, creation_id.clone()),
                        &EntityBlueprintId::of_object(*node_id, blueprint_id),
                    );
                    db_context.cf(BlueprintAndCreationIndexedObjectsCf).put(
                        &(package_address, hash(&blueprint_name), creation_id),
                        &ObjectBlueprintNameV1 {
                            node_id: *node_id,
                            blueprint_name,
                        },
                    );
                }
                TypeInfoSubstate::KeyValueStore(_kv_store_info) => {
                    db_context.cf(TypeAndCreationIndexedEntitiesCf).put(
                        &(entity_type, creation_id),
                        &EntityBlueprintId::of_kv_store(*node_id),
                    );
                }
                TypeInfoSubstate::GlobalAddressReservation(_)
                | TypeInfoSubstate::GlobalAddressPhantom(_) => {
                    panic!("should not be persisted: {:?}", type_info)
                }
            }
        }
    }

    fn ensure_entity_listing_indices(&self) {
        const TXN_FLUSH_INTERVAL: u64 = 10_000;
        const PROGRESS_LOG_INTERVAL: u64 = 1_000_000;

        let db_context = self.open_rw_context();

        if !self.config.enable_entity_listing_indices {
            info!("Entity listing indices are disabled.");
            // We remove the indices' data and metadata in a single, cheap write batch:
            db_context.cf(TypeAndCreationIndexedEntitiesCf).delete_all();
            db_context
                .cf(BlueprintAndCreationIndexedObjectsCf)
                .delete_all();
            db_context
                .cf(ExtensionsDataCf)
                .delete(&ExtensionsDataKey::EntityListingIndicesLastProcessedStateVersion);
            info!("Deleted entity listing indices.");
            return;
        }

        info!("Entity listing indices are enabled.");
        let last_processed_state_version = db_context
            .cf(ExtensionsDataCf)
            .get(&ExtensionsDataKey::EntityListingIndicesLastProcessedStateVersion)
            .map(StateVersion::from_be_bytes)
            .unwrap_or(StateVersion::pre_genesis());
        let catchup_from_version = last_processed_state_version.next().expect("next version");

        let mut receipts_iter = db_context
            .cf(TransactionReceiptsCf)
            .iterate_from(&catchup_from_version, Direction::Forward)
            .peekable();

        while let Some((state_version, receipt)) = receipts_iter.next() {
            self.batch_update_entity_listing_indices(
                &db_context,
                state_version,
                &receipt.state_changes.substate_level_changes,
            );
            if state_version.number() % TXN_FLUSH_INTERVAL == 0 || receipts_iter.peek().is_none() {
                if state_version.number() % PROGRESS_LOG_INTERVAL == 0 {
                    info!("Entity listing indices updated to {}", state_version);
                }
                db_context.cf(ExtensionsDataCf).put(
                    &ExtensionsDataKey::EntityListingIndicesLastProcessedStateVersion,
                    &state_version.to_be_bytes().to_vec(),
                );
                db_context.flush();
            }
        }
        info!("Caught up Entity listing indices.");
    }
}

impl<R: WriteableRocks> AccountChangeIndexExtension for StateManagerDatabase<R> {
    fn account_change_index_last_processed_state_version(&self) -> StateVersion {
        self.open_read_context()
            .cf(ExtensionsDataCf)
            .get(&ExtensionsDataKey::AccountChangeIndexLastProcessedStateVersion)
            .map(StateVersion::from_be_bytes)
            .unwrap_or(StateVersion::pre_genesis())
    }

    fn catchup_account_change_index(&self) {
        if !self.config.enable_account_change_index {
            return; // Nothing to do
        }

        const MAX_TRANSACTION_BATCH: u64 = 16 * 1024;

        info!("Account Change Index is enabled!");

        let last_state_version = self.max_state_version();
        let mut last_processed_state_version =
            self.account_change_index_last_processed_state_version();

        if last_processed_state_version == last_state_version {
            return;
        }

        info!("Account Change Index is behind at state version {last_processed_state_version} out of {last_state_version}. Catching up ...");

        while last_processed_state_version < last_state_version {
            last_processed_state_version = self.update_account_change_index_from_store(
                last_processed_state_version
                    .next()
                    .expect("Invalid next state version!"),
                MAX_TRANSACTION_BATCH,
            );
            info!("Account Change Index updated to {last_processed_state_version}/{last_state_version}");
        }

        info!("Account Change Index catchup done!");
    }
}

impl<R: WriteableRocks> RestoreDecember2023LostSubstates for StateManagerDatabase<R> {
    fn restore_december_2023_lost_substates(&self, network: &NetworkDefinition) {
        let db_context = self.open_rw_context();
        let extension_data_cf = db_context.cf(ExtensionsDataCf);
        let december_2023_lost_substates_restored =
            extension_data_cf.get(&ExtensionsDataKey::December2023LostSubstatesRestored);

        let should_restore_substates = if network.id == NetworkDefinition::mainnet().id {
            // For mainnet, we have a tested, working fix at an epoch learnt during investigation:

            // Skip restoration if substates already restored
            if december_2023_lost_substates_restored.is_some() {
                return;
            }

            // Substates were deleted on the transition to epoch 51817 so no need to restore
            // substates if the current epoch has not reached this epoch yet.
            self.get_latest_epoch_proof()
                .is_some_and(|p| p.ledger_header.next_epoch.unwrap().epoch.number() >= 51817)
        } else {
            // For other networks, we can calculate the "problem" epoch from theoretical principles:
            let (Some(first_proof), Some(latest_epoch_proof)) =
                (self.get_first_proof(), self.get_latest_epoch_proof())
            else {
                return; // empty ledger; no fix needed
            };
            let first_epoch = first_proof.ledger_header.epoch.number();
            let last_epoch = latest_epoch_proof.ledger_header.epoch.number();
            // magic number below is: (256 * 3 / 4 - 1) * 100 - 1
            let problem_at_end_of_epoch = first_epoch + 19099;
            // Due to another bug, stokenet nodes may mistakenly believe that they already applied
            // the fix. Thus, we have to ignore the `december_2023_lost_substates_restored` flag and
            // make a decision based on "being stuck in the problematic epoch range". The fix is
            // effectively idempotent, so we are fine with re-running it in an edge case.
            last_epoch >= problem_at_end_of_epoch && last_epoch <= (problem_at_end_of_epoch + 2)
        };

        if should_restore_substates {
            info!("Restoring lost substates...");
            let last_state_version = self
                .get_latest_proof()
                .map_or(StateVersion::of(1u64), |s| s.ledger_header.state_version);

            let txn_tracker_db_node_key =
                SpreadPrefixKeyMapper::to_db_node_key(TRANSACTION_TRACKER.as_node_id());

            let substates_cf = db_context.cf(SubstatesCf);

            let receipts_iter: Box<dyn Iterator<Item = (StateVersion, LedgerTransactionReceipt)>> =
                db_context
                    .cf(TransactionReceiptsCf)
                    .iterate_from(&StateVersion::of(1u64), Direction::Forward);

            for (version, receipt) in receipts_iter {
                for (substate_ref, change) in receipt.state_changes.substate_level_changes.iter() {
                    let db_partition_key =
                        SpreadPrefixKeyMapper::to_db_partition_key(&substate_ref.0, substate_ref.1);

                    // The substate was deleted if it's DbNodeKey is lexicographically greater than the DbNodeKey
                    // of the transaction tracker. So here we re-flash the substates directly into the state store.
                    if db_partition_key.node_key.gt(&txn_tracker_db_node_key) {
                        let sort_key = SpreadPrefixKeyMapper::to_db_sort_key(&substate_ref.2);
                        let substate_key = (db_partition_key.clone(), sort_key);

                        match change {
                            SubstateChangeAction::Create { new }
                            | SubstateChangeAction::Update { new, .. } => {
                                substates_cf.put(&substate_key, new);
                            }
                            SubstateChangeAction::Delete { .. } => {
                                substates_cf.delete(&substate_key);
                            }
                        }
                    }
                }

                if version.number() % 10000 == 0 {
                    db_context.flush();
                    info!(
                        "Scanned {} of {} transactions...",
                        version.number(),
                        last_state_version.number()
                    );
                }
            }

            info!("Finished restoring lost substates!");
        }

        db_context.cf(ExtensionsDataCf).put(
            &ExtensionsDataKey::December2023LostSubstatesRestored,
            &vec![],
        );
        db_context.flush();
    }
}

impl<R: ReadableRocks> IterableAccountChangeIndex for StateManagerDatabase<R> {
    fn get_state_versions_for_account_iter(
        &self,
        account: GlobalAddress,
        from_state_version: StateVersion,
    ) -> Box<dyn Iterator<Item = StateVersion> + '_> {
        Box::new(
            self.open_read_context()
                .cf(AccountChangeStateVersionsCf)
                .iterate_from(&(account, from_state_version), Direction::Forward)
                .take_while(move |((next_account, _), _)| next_account == &account)
                .map(|((_, state_version), _)| state_version),
        )
    }
}

impl<R: ReadableRocks> EntityListingIndex for StateManagerDatabase<R> {
    fn get_created_entity_iter(
        &self,
        entity_type: EntityType,
        from_creation_id: Option<&CreationId>,
    ) -> Box<dyn Iterator<Item = (CreationId, EntityBlueprintId)> + '_> {
        let from_creation_id = from_creation_id.cloned().unwrap_or_else(CreationId::zero);
        Box::new(
            self.open_read_context()
                .cf(TypeAndCreationIndexedEntitiesCf)
                .iterate_group_from(&(entity_type, from_creation_id), Direction::Forward)
                .map(|((_, creation_id), entity_blueprint_id)| (creation_id, entity_blueprint_id)),
        )
    }

    fn get_blueprint_entity_iter(
        &self,
        blueprint_id: &BlueprintId,
        from_creation_id: Option<&CreationId>,
    ) -> Box<dyn Iterator<Item = (CreationId, EntityBlueprintId)> + '_> {
        let BlueprintId {
            package_address,
            blueprint_name,
        } = blueprint_id;
        let blueprint_name_hash = hash(blueprint_name);
        let from_creation_id = from_creation_id.cloned().unwrap_or_else(CreationId::zero);
        Box::new(
            self.open_read_context()
                .cf(BlueprintAndCreationIndexedObjectsCf)
                .iterate_group_from(
                    &(*package_address, blueprint_name_hash, from_creation_id),
                    Direction::Forward,
                )
                .map(
                    |((package_address, _, creation_id), object_blueprint_name)| {
                        (
                            creation_id,
                            EntityBlueprintId::of_object(
                                object_blueprint_name.node_id,
                                BlueprintId::new(
                                    &package_address,
                                    object_blueprint_name.blueprint_name,
                                ),
                            ),
                        )
                    },
                ),
        )
    }
}

impl<R: ReadableRocks> LeafSubstateValueStore for StateManagerDatabase<R> {
    fn get_associated_value(&self, tree_node_key: &StoredTreeNodeKey) -> Option<DbSubstateValue> {
        self.open_read_context()
            .cf(AssociatedStateTreeValuesCf)
            .get(tree_node_key)
    }
}

#[cfg(test)]
mod wal_relocation_tests {
    use super::{relocate_write_ahead_logs, tuned_db_options};
    use rocksdb::{Options, DB};

    #[test]
    fn moves_only_numbered_logs_back_and_keeps_their_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path();
        let wal = db.join("wal");
        std::fs::create_dir_all(&wal).unwrap();
        std::fs::write(wal.join("000123.log"), b"wal-bytes").unwrap();
        std::fs::write(db.join("LOG"), b"info").unwrap();
        std::fs::write(db.join("000124.sst"), b"sst").unwrap();
        relocate_write_ahead_logs(&wal, db);
        assert_eq!(std::fs::read(db.join("000123.log")).unwrap(), b"wal-bytes");
        assert!(!wal.exists(), "the emptied old WAL directory is removed");
        assert!(db.join("LOG").exists() && db.join("000124.sst").exists());
        // Idempotent: a second open finds nothing left to move.
        relocate_write_ahead_logs(&wal, db);
        assert!(db.join("000123.log").exists());
    }

    #[test]
    fn other_files_keep_the_old_directory() {
        let dir = tempfile::tempdir().unwrap();
        let wal = dir.path().join("wal");
        std::fs::create_dir_all(&wal).unwrap();
        std::fs::write(wal.join("notes.txt"), b"x").unwrap();
        relocate_write_ahead_logs(&wal, dir.path());
        assert!(wal.join("notes.txt").exists());
    }

    #[test]
    fn a_database_without_the_old_directory_needs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        relocate_write_ahead_logs(&dir.path().join("wal"), dir.path());
        assert!(!dir.path().join("wal").exists());
    }

    #[test]
    #[should_panic(expected = "refusing to guess")]
    fn a_log_in_both_places_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let wal = dir.path().join("wal");
        std::fs::create_dir_all(&wal).unwrap();
        std::fs::write(dir.path().join("000001.log"), b"a").unwrap();
        std::fs::write(wal.join("000001.log"), b"b").unwrap();
        relocate_write_ahead_logs(&wal, dir.path());
    }

    fn stock_reads(path: &std::path::Path) -> Option<Vec<u8>> {
        let db = DB::open_default(path).unwrap();
        db.get(b"version").unwrap()
    }

    /// The bug this layout fixes: a write that is only in the WAL (clean close, no flush) must
    /// survive a stock build opening the database after this fork.
    #[test]
    fn a_stock_build_reads_unflushed_writes_made_by_this_fork() {
        let dir = tempfile::tempdir().unwrap();
        {
            let db = DB::open(&tuned_db_options(), dir.path()).unwrap();
            db.put(b"version", b"42").unwrap();
        }
        assert_eq!(stock_reads(dir.path()).as_deref(), Some(&b"42"[..]));
    }

    /// A database left by the earlier fork layout (WAL in `<db>/wal`) is readable by a stock build
    /// once this fork has opened it.
    #[test]
    fn the_old_fork_layout_is_moved_back_before_open() {
        let dir = tempfile::tempdir().unwrap();
        let wal = dir.path().join("wal");
        {
            let mut old = Options::default();
            old.create_if_missing(true);
            old.set_wal_dir(&wal);
            let db = DB::open(&old, dir.path()).unwrap();
            db.put(b"version", b"42").unwrap();
        }
        relocate_write_ahead_logs(&wal, dir.path());
        {
            let db = DB::open(&tuned_db_options(), dir.path()).unwrap();
            assert_eq!(db.get(b"version").unwrap().as_deref(), Some(&b"42"[..]));
        }
        assert_eq!(stock_reads(dir.path()).as_deref(), Some(&b"42"[..]));
    }
}

#[cfg(test)]
mod receipts_cache_tests {
    use super::*;

    /// Bytes of index blocks a table keeps outside any cache after all its rows are read.
    fn index_bytes_outside_the_cache(db: &DB, name: &str) -> u64 {
        let table = db.cf_handle(name).unwrap();
        // Rows as large as a block, so that every row has its own index entry.
        let row = vec![7u8; 64 * 1024];
        for version in 0..2_000u64 {
            db.put_cf(table, version.to_be_bytes(), &row).unwrap();
        }
        db.flush_cf(table).unwrap();
        for version in 0..2_000u64 {
            let read = db.get_cf(table, version.to_be_bytes()).unwrap();
            assert_eq!(read.as_deref(), Some(&row[..]));
        }
        db.property_int_value_cf(table, "rocksdb.estimate-table-readers-mem")
            .unwrap()
            .unwrap()
    }

    /// The receipts' indexes count inside their cache; those of the tables that execution reads
    /// stay loaded, so no proposal ever waits for one to come back from disk.
    #[test]
    fn only_the_receipts_keep_their_indexes_in_a_cache() {
        let dir = tempfile::tempdir().unwrap();
        let families = column_family_descriptors(&ALL_STATE_MANAGER_COLUMN_FAMILIES);
        let db = DB::open_cf_descriptors(&tuned_db_options(), dir.path(), families).unwrap();
        let receipts = index_bytes_outside_the_cache(&db, TransactionReceiptsCf::NAME);
        assert!(receipts < 16 * 1024, "receipts: {receipts} bytes outside");
        for name in [SubstatesCf::NAME, StateTreeNodesCf::NAME] {
            let state = index_bytes_outside_the_cache(&db, name);
            assert!(state > 32 * 1024, "{name}: only {state} bytes loaded");
        }
    }
}
