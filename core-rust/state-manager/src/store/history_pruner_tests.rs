use super::*;
use crate::test::{
    commit_round_updates_until_epoch, create_bootstrapped_state_manager_with_rounds_per_epoch,
};

#[test]
fn the_kept_window_never_reaches_into_the_intent_replay_window() {
    let config = |keep_epochs| HistoryPrunerConfig {
        keep_epochs,
        allowed_file: PathBuf::from("/x"),
        batch_versions: 1,
        batches_per_run: 1,
        pause_between_batches: Duration::ZERO,
        interval: Duration::from_secs(1),
    };
    assert_eq!(config(10).effective_keep_epochs(), 8_784);
    assert_eq!(config(20_000).effective_keep_epochs(), 20_000);
}

#[test]
fn the_mainnet_receipt_ranges_are_the_three_signalled_updates() {
    let config = resolve_protocol_config(&NetworkDefinition::mainnet());
    let enacted = [
        (ProtocolVersionName::anemone(), 70_575),
        (ProtocolVersionName::bottlenose(), 105_353),
        (ProtocolVersionName::cuttlefish_part1(), 160_923),
    ];
    assert_eq!(
        readiness_receipt_ranges(&config.protocol_update_triggers, &enacted),
        vec![(68_867, 70_577), (100_259, 105_355), (154_650, 160_925)]
    );
    // Not enacted (yet): the scan reads to the top, so everything from its start stays.
    let pending = readiness_receipt_ranges(&config.protocol_update_triggers, &enacted[..2]);
    assert_eq!(pending[2], (154_650, u64::MAX));
}

#[test]
fn a_batch_prunes_its_range_atomically_keeps_what_it_must_and_resumes_idempotently() {
    let tmp = tempfile::tempdir().unwrap();
    let state_manager = create_bootstrapped_state_manager_with_rounds_per_epoch(
        StateManagerConfig::new_for_testing(tmp.path().to_str().unwrap()),
        3,
    );
    commit_round_updates_until_epoch(&state_manager, Epoch::of(12));
    let v = StateVersion::of;
    let database = state_manager.database.lock();
    let first = database.get_first_stored_transaction_version().unwrap();
    let top = database.max_state_version();
    let to = v(first.number() + 10);
    assert!(
        top > to.next().unwrap(),
        "enough history to prune: top {top:?}, first {first:?}"
    );
    let kept = v(first.number() + 5);
    let gone = v(first.number() + 4);
    let gone_hash = database
        .get_committed_transaction_identifiers(gone)
        .unwrap()
        .transaction_hashes
        .ledger_transaction_hash;
    assert_eq!(
        database.get_txn_state_version_by_identifier(&gone_hash),
        Some(gone)
    );

    let stats = database.prune_history_batch(first, to, &[kept]);
    assert_eq!(stats.transactions, 10);
    assert_eq!(stats.kept_receipts, 1);
    assert_eq!(database.get_history_pruning_progress(), Some(to));
    assert_eq!(database.get_first_stored_transaction_version(), Some(to));
    assert!(database
        .get_committed_ledger_transaction_receipt(kept)
        .is_some());
    assert!(database
        .get_committed_ledger_transaction_receipt(gone)
        .is_none());
    assert!(database
        .get_committed_transaction_identifiers(gone)
        .is_none());
    assert_eq!(
        database.get_txn_state_version_by_identifier(&gone_hash),
        None
    );
    // Everything from `to` on is untouched.
    assert!(database
        .get_committed_ledger_transaction_receipt(to)
        .is_some());
    assert!(database.get_committed_transaction(to).is_some());

    // Running the same batch again (as after a crash right after the write) changes nothing.
    let again = database.prune_history_batch(first, to, &[kept]);
    assert_eq!(again.transactions, 0);
    assert_eq!(database.get_history_pruning_progress(), Some(to));
    assert!(database
        .get_committed_ledger_transaction_receipt(kept)
        .is_some());

    // A peer asking to sync from below the floor is told at once that there is nothing to serve.
    assert!(matches!(
        database.get_syncable_txns_and_proof(gone, 100, 10_000_000),
        Err(GetSyncableTxnsAndProofError::NothingToServeAtTheGivenStateVersion)
    ));
    // The version just below the floor is the first one refused...
    assert!(matches!(
        database.get_syncable_txns_and_proof(StateVersion::of(to.number() - 1), 100, 10_000_000),
        Err(GetSyncableTxnsAndProofError::NothingToServeAtTheGivenStateVersion)
    ));
    // ...and the floor itself is served, starting with its own transaction.
    let served = database
        .get_syncable_txns_and_proof(to, 100, 10_000_000)
        .expect("the floor is served");
    assert!(!served.txns.is_empty());
    assert_eq!(
        Some(&served.txns[0]),
        database.get_committed_transaction(to).as_ref()
    );
    // Nor is anything served past the top of the ledger.
    let past_top = StateVersion::of(database.max_state_version().number() + 1);
    assert!(matches!(
        database.get_syncable_txns_and_proof(past_top, 100, 10_000_000),
        Err(GetSyncableTxnsAndProofError::NothingToServeAtTheGivenStateVersion)
    ));
    drop(database);

    // The node keeps committing on a pruned database.
    commit_round_updates_until_epoch(&state_manager, Epoch::of(14));
}

#[test]
fn nothing_is_pruned_without_permission_nor_past_it_nor_past_the_kept_window() {
    let version = |n| Some(StateVersion::of(n));
    assert_eq!(prune_target(version(50), None), None);
    assert_eq!(prune_target(None, version(30)), None);
    assert_eq!(prune_target(version(50), version(30)), version(30));
    assert_eq!(prune_target(version(50), version(70)), version(50));
}

#[test]
fn every_run_writes_the_status_radixd_reads_even_without_permission() {
    let tmp = tempfile::tempdir().unwrap();
    let state_manager = create_bootstrapped_state_manager_with_rounds_per_epoch(
        StateManagerConfig::new_for_testing(tmp.path().to_str().unwrap()),
        3,
    );
    commit_round_updates_until_epoch(&state_manager, Epoch::of(4));
    let config = HistoryPrunerConfig {
        keep_epochs: 1,
        allowed_file: tmp.path().join("history_pruning_allowed"),
        batch_versions: 10,
        batches_per_run: 1,
        pause_between_batches: Duration::ZERO,
        interval: Duration::from_secs(60),
    };
    assert_eq!(
        config.status_file(),
        tmp.path().join("history_pruning_status.json")
    );
    let first = state_manager
        .database
        .lock()
        .get_first_stored_transaction_version()
        .unwrap();
    let pruner = HistoryPruner::new(
        state_manager.database.clone(),
        config.clone(),
        &NetworkDefinition::simulator(),
    );
    // No permission file: nothing pruned, but the status says so.
    assert_eq!(pruner.run(), 0);
    let status: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(config.status_file()).unwrap()).unwrap();
    assert_eq!(status["schema"], 1);
    assert_eq!(status["allowed"], serde_json::Value::Null);
    // A ledger younger than the replay window has no floor yet.
    assert_eq!(status["floor"], serde_json::Value::Null);
    assert_eq!(status["keep_epochs"], 8_784);
    assert_eq!(status["first_kept_version"], first.number());
    // With permission the young ledger is still not pruned: the window protects it.
    std::fs::write(&config.allowed_file, "999999999\n").unwrap();
    assert_eq!(pruner.run(), 0);
    let status: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(config.status_file()).unwrap()).unwrap();
    assert_eq!(status["allowed"], 999_999_999);
    assert_eq!(status["last_prune"], serde_json::Value::Null);
}

#[test]
fn the_status_text_is_the_json_radixd_parses() {
    let mut status = PruningStatus {
        keep_epochs: 8_784,
        first_kept_version: 10,
        floor: Some(20),
        allowed: None,
        last_prune: None,
        updated_unix: 1_800_000_000,
    };
    let v: serde_json::Value = serde_json::from_str(&status.to_json()).unwrap();
    assert_eq!(v["floor"], 20);
    assert_eq!(v["allowed"], serde_json::Value::Null);
    assert_eq!(v["last_prune"], serde_json::Value::Null);
    status.last_prune = Some(LastPrune {
        transactions: 801,
        ms: 303,
        unix: 1_799_999_000,
    });
    let v: serde_json::Value = serde_json::from_str(&status.to_json()).unwrap();
    assert_eq!(v["last_prune"]["transactions"], 801);
    assert_eq!(v["last_prune"]["unix"], 1_799_999_000_u64);
}

#[test]
fn a_long_catch_up_is_one_line_every_ten_minutes_with_everything_added_up() {
    let stats = |transactions, hash_rows, kept_receipts| HistoryBatchStats {
        transactions,
        hash_rows,
        kept_receipts,
    };
    let start = std::time::Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let mut unlogged = Unlogged::default();
    assert_eq!(
        unlogged.line(at(0)),
        None,
        "nothing pruned, nothing to tell"
    );

    // The first run is told at once.
    unlogged.add((1, 100), &stats(99, 98, 1), Duration::from_millis(5));
    unlogged.target = 500;
    assert_eq!(
        unlogged.line(at(0)).as_deref(),
        Some("history pruning: versions 1..100 pruned, runs: 1 (99 transactions, 98 hash index rows, 1 epoch-change receipts kept), 5 ms of work; pruning may go up to version 500")
    );

    unlogged.add((100, 200), &stats(100, 90, 2), Duration::from_millis(7));
    unlogged.target = 510;
    assert_eq!(unlogged.line(at(599)), None);
    unlogged.add((200, 250), &stats(50, 40, 3), Duration::from_millis(8));
    unlogged.target = 520;
    assert_eq!(
        unlogged.line(at(600)).as_deref(),
        Some("history pruning: versions 100..250 pruned, runs: 2 (150 transactions, 130 hash index rows, 5 epoch-change receipts kept), 15 ms of work; pruning may go up to version 520")
    );

    // Once told, it is not told again, however long it goes without pruning.
    assert_eq!(unlogged.line(at(9_000)), None);
}
