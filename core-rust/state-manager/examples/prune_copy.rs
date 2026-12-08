//! Prunes a COPY of a node's `state_manager` database to a recent window, for the H0–H4 checks
//! (plan §3.5.5). Never run it on a live node's database.
//!
//!   cargo run --example prune_copy -- <db> <keep_epochs> [<network>]
//!
//! Keeps the last `keep_epochs` epochs (this also covers the intent-replay window of H4 when
//! `keep_epochs` ≥ 8640 plus a margin), the epoch-change receipts the node reads at boot (H0), and
//! all proofs. Without `<network>` every epoch-change receipt is kept. With it (`mainnet`,
//! `stokenet`) only those the readiness scan of a signalled protocol update reads: from its lower
//! bound minus its longest required support up to the epoch it was enacted at (the scan stops
//! there), and to the top when it was not enacted (the scan then reads every later epoch). Deletes, below the floor version:
//! - receipts (except the kept epoch changes), local executions, identifiers, both accumulator
//!   slices and raw transactions (version-keyed: range deletes);
//! - ledger-transaction, intent, notarized and finalized-subintent hashes whose version is below
//!   the floor (hash-keyed: point deletes).
//!
//! Then compacts what it touched and prints every column family's size before and after.
//!
//! With `DROP_READINESS_CACHE=1` it also deletes the protocol-update readiness cache, so the next
//! boot runs the readiness scan over the receipts that were kept: the check that none it needs
//! was deleted.
use rocksdb::{BottommostLevelCompaction, CompactOptions, DBCompressionType, Options, DB};
use state_manager::engine_prelude::*;
use state_manager::prelude::*;

const VERSION_KEYED: [&str; 5] = [
    "local_transaction_executions",
    "committed_transaction_identifiers",
    "transaction_accu_tree_slices",
    "receipt_accu_tree_slices",
    "raw_ledger_transactions",
];
const HASH_KEYED: [&str; 4] = [
    "ledger_transaction_hashes",
    "intent_hashes",
    "notarized_transaction_hashes",
    "finalized_subintent_hashes",
];

fn be(v: u64) -> [u8; 8] {
    v.to_be_bytes()
}

fn size(db: &DB, cf: &str) -> u64 {
    db.cf_handle(cf)
        .and_then(|h| {
            db.property_int_value_cf(&h, "rocksdb.total-sst-files-size")
                .ok()
                .flatten()
        })
        .unwrap_or(0)
}

fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        })
        .map_or(0, |kb: u64| kb / 1024)
}

/// Epoch ranges (keys of `epoch_ledger_proofs`, inclusive start, exclusive end) whose
/// epoch-change receipts the readiness scan reads at boot. `enacted` pairs each protocol version
/// an epoch proof announces as next with that proof's key: the epoch it starts, where the scan
/// finds the enactment and stops.
fn readiness_ranges(
    triggers: &[ProtocolUpdateTrigger],
    enacted: &[(ProtocolVersionName, u64)],
) -> Vec<(u64, u64)> {
    let mut ranges = triggers
        .iter()
        .filter_map(|t| match &t.enactment_condition {
            ProtocolUpdateEnactmentCondition::EnactAtStartOfEpochIfValidatorsReady {
                lower_bound_inclusive,
                upper_bound_exclusive: _,
                readiness_thresholds,
            } => {
                let support = readiness_thresholds
                    .iter()
                    .map(|r| r.required_consecutive_completed_epochs_of_support)
                    .max()
                    .unwrap_or(0);
                let from = lower_bound_inclusive.number().saturating_sub(support);
                // One epoch past the enactment: a margin that costs one receipt.
                let to = enacted
                    .iter()
                    .find(|(name, _)| *name == t.next_protocol_version)
                    .map_or(u64::MAX, |(_, epoch)| epoch.saturating_add(2));
                Some((from, to))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    ranges
}

macro_rules! step {
    ($($arg:tt)*) => { eprintln!("[{} MB] {}", rss_mb(), format!($($arg)*)) };
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = &args[1];
    let keep_epochs: u64 = args[2].parse().expect("keep_epochs");
    // Same table format as R1 (zstd, 64 KiB blocks, 256 MiB files), so the compaction that frees
    // the space also writes what is kept in the node's own format: one pass, not two.
    let r1 = || {
        let mut o = Options::default();
        o.set_compression_type(DBCompressionType::Zstd);
        o.set_bottommost_compression_type(DBCompressionType::Zstd);
        o.set_target_file_size_base(256 * 1024 * 1024);
        let mut block = rocksdb::BlockBasedOptions::default();
        block.set_block_size(64 * 1024);
        o.set_block_based_table_factory(&block);
        o
    };
    let mut opts = r1();
    // The WAL lives where the stock build keeps it. A copy made by an earlier fork build may
    // still have its logs in `wal/`: move them back first, or RocksDB would not replay them.
    let old_wal = std::path::Path::new(path).join("wal");
    if let Ok(entries) = std::fs::read_dir(&old_wal) {
        for log in entries.filter_map(Result::ok).map(|e| e.path()) {
            if log.extension().is_some_and(|x| x == "log") {
                let target = std::path::Path::new(path).join(log.file_name().expect("a name"));
                assert!(!target.exists(), "{} is in both places", target.display());
                std::fs::rename(&log, &target).expect("move a WAL file back");
            }
        }
        let _ = std::fs::remove_dir(&old_wal);
    }
    opts.set_max_open_files(2_000);
    let names = DB::list_cf(&opts, path).expect("list column families");
    let cfs = names
        .iter()
        .map(|n| rocksdb::ColumnFamilyDescriptor::new(n, r1()));
    step!("opening");
    let db = DB::open_cf_descriptors(&opts, path, cfs).expect("open copy");
    step!("opened");
    let before: Vec<(String, u64)> = names.iter().map(|n| (n.clone(), size(&db, n))).collect();

    // Epoch-change versions, from the epoch proofs (key: epoch, u64 big-endian).
    let epochs = db.cf_handle("epoch_ledger_proofs").expect("epoch proofs");
    let mut changes: Vec<(u64, u64)> = Vec::new();
    let mut enacted: Vec<(ProtocolVersionName, u64)> = Vec::new();
    for item in db.iterator_cf(&epochs, rocksdb::IteratorMode::Start) {
        let (key, value) = item.expect("read epoch proof");
        let epoch = u64::from_be_bytes(key.as_ref().try_into().expect("epoch key"));
        let proof = scrypto_decode::<VersionedLedgerProof>(&value)
            .expect("epoch proof sbor")
            .fully_update_and_into_latest_version();
        if let Some(name) = &proof.ledger_header.next_protocol_version {
            enacted.push((name.clone(), epoch));
        }
        changes.push((epoch, proof.ledger_header.state_version.number()));
    }
    step!("read {} epoch proofs", changes.len());
    let network = args.get(3).map(|n| match n.as_str() {
        "mainnet" => NetworkDefinition::mainnet(),
        "stokenet" => NetworkDefinition::stokenet(),
        other => panic!("unknown network {other}"),
    });
    let ranges = network.as_ref().map(|n| {
        readiness_ranges(
            &resolve_protocol_config(n).protocol_update_triggers,
            &enacted,
        )
    });
    // Whether the receipt of the epoch change into `epoch` stays.
    let keep_receipt = |epoch: u64| match &ranges {
        None => true,
        Some(r) => r.iter().any(|(from, to)| (*from..*to).contains(&epoch)),
    };
    if let Some(r) = &ranges {
        println!("readiness ranges kept: {r:?}; enacted: {enacted:?}");
    }
    let (last_epoch, _) = *changes.last().expect("at least one epoch");
    let floor_epoch = last_epoch.saturating_sub(keep_epochs);
    let floor = changes
        .iter()
        .find(|(e, _)| *e >= floor_epoch)
        .map_or(1, |(_, v)| *v);
    println!(
        "epochs {}..={last_epoch}; keeping epochs >= {floor_epoch}: versions >= {floor}",
        changes[0].0
    );

    if std::env::var("DROP_READINESS_CACHE").is_ok_and(|v| v == "1") {
        let ext = db.cf_handle("extensions_data").expect("extensions data");
        db.delete_cf(&ext, b"protocol_update_readiness_cache")
            .expect("delete readiness cache");
        println!("readiness cache deleted: the next boot scans the kept receipts");
    }

    // Receipts: delete between the kept epoch-change versions, so those receipts stay.
    let receipts = db.cf_handle("transaction_receipts").expect("receipts");
    let mut start = 1u64;
    let kept = changes
        .iter()
        .filter(|(e, v)| *v < floor && keep_receipt(*e))
        .count();
    println!("epoch-change receipts kept below the floor: {kept}");
    for &(_, v) in changes
        .iter()
        .filter(|(e, v)| *v < floor && keep_receipt(*e))
    {
        if start < v {
            db.delete_range_cf(&receipts, be(start), be(v))
                .expect("delete receipts");
        }
        start = v + 1;
    }
    if start < floor {
        db.delete_range_cf(&receipts, be(start), be(floor))
            .expect("delete receipts");
    }
    step!("receipts range-deleted");
    for cf in VERSION_KEYED {
        let h = db.cf_handle(cf).expect(cf);
        db.delete_range_cf(&h, be(1), be(floor))
            .expect("delete range");
    }
    let mut deleted = 0u64;
    step!("version-keyed range-deleted");
    for cf in HASH_KEYED {
        step!("deleting old rows of {cf}");
        let h = db.cf_handle(cf).expect(cf);
        let mut batch = rocksdb::WriteBatch::default();
        for item in db.iterator_cf(&h, rocksdb::IteratorMode::Start) {
            let (key, value) = item.expect("read hash index");
            if value.len() == 8 && u64::from_be_bytes(value.as_ref().try_into().unwrap()) < floor {
                batch.delete_cf(&h, key);
                deleted += 1;
                // Bounded batches: mainnet has hundreds of millions of rows here.
                if batch.len() >= 200_000 {
                    db.write(std::mem::take(&mut batch)).expect("write deletes");
                }
            }
        }
        db.write(batch).expect("write deletes");
    }
    println!("hash-index rows deleted: {deleted}");

    let mut co = CompactOptions::default();
    co.set_bottommost_level_compaction(BottommostLevelCompaction::Force);
    for cf in VERSION_KEYED
        .iter()
        .chain(HASH_KEYED.iter())
        .chain(["transaction_receipts"].iter())
    {
        db.compact_range_cf_opt(
            &db.cf_handle(cf).unwrap(),
            None::<&[u8]>,
            None::<&[u8]>,
            &co,
        );
    }
    let mut total = (0u64, 0u64);
    for (name, b) in before {
        let a = size(&db, &name);
        total.0 += b;
        total.1 += a;
        if b != a {
            println!("{name}\t{b} -> {a}");
        }
    }
    println!("TOTAL\t{} -> {}", total.0, total.1);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signalled(
        name: ProtocolVersionName,
        lower: u64,
        upper: u64,
        supports: &[u64],
    ) -> ProtocolUpdateTrigger {
        ProtocolUpdateTrigger {
            next_protocol_version: name,
            enactment_condition:
                ProtocolUpdateEnactmentCondition::EnactAtStartOfEpochIfValidatorsReady {
                    lower_bound_inclusive: Epoch::of(lower),
                    upper_bound_exclusive: Epoch::of(upper),
                    readiness_thresholds: supports
                        .iter()
                        .map(|s| SignalledReadinessThreshold {
                            required_ratio_of_stake_supported: dec!(0.75),
                            required_consecutive_completed_epochs_of_support: *s,
                        })
                        .collect(),
                },
        }
    }

    #[test]
    fn enacted_updates_keep_their_scan_and_pending_ones_keep_everything_after() {
        let triggers = vec![
            signalled(ProtocolVersionName::anemone(), 70_019, 74_051, &[1152, 100]),
            signalled(ProtocolVersionName::bottlenose(), 104_291, 112_355, &[4032]),
            ProtocolUpdateTrigger {
                next_protocol_version: ProtocolVersionName::eagle_ray(),
                enactment_condition:
                    ProtocolUpdateEnactmentCondition::EnactAtStartOfEpochUnconditionally(Epoch::of(
                        300_000,
                    )),
            },
        ];
        let enacted = [
            (ProtocolVersionName::anemone(), 70_100),
            (ProtocolVersionName::eagle_ray(), 300_000),
        ];
        let ranges = readiness_ranges(&triggers, &enacted);
        assert_eq!(ranges, vec![(68_867, 70_102), (100_259, u64::MAX)]);
    }
}
