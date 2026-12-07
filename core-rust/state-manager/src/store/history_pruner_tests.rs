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
    drop(database);

    // The node keeps committing on a pruned database.
    commit_round_updates_until_epoch(&state_manager, Epoch::of(14));
}
