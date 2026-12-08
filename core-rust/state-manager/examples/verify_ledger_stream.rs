//! Verifies pages of `/core/stream/ledger-transactions` (N10a) without trusting the node.
//!
//! For every streamed version it recomputes:
//! - the ledger transaction hash from the raw transaction, against the identifiers;
//! - the `ConsensusReceipt` hash from the on-ledger receipt, appended to the epoch's receipt
//!   accumulator, against the resultant `receipt_root`;
//! - the transaction accumulator, against the resultant `transaction_root`.
//!
//! The roots are what the validators sign (ledger proofs), so a match means the content is the
//! signed ledger. The first item of the first page must be the epoch-change transaction that ended
//! the previous epoch: its roots seed the new epoch's trees (the node counts an epoch's versions
//! from that transaction, `EpochAwareAccuTreeFactory`).
//!
//!   cargo run --example verify_ledger_stream -- <page.json>...
use state_manager::accumulator_tree::*;
use state_manager::engine_prelude::*;
use state_manager::prelude::*;
use state_manager::EpochAwareAccuTreeFactory;
use std::collections::HashMap;

struct MemStore<N>(HashMap<StateVersion, TreeSlice<N>>);

impl<N> Default for MemStore<N> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<N: Clone> ReadableAccuTreeStore<StateVersion, N> for MemStore<N> {
    fn get_tree_slice(&self, key: &StateVersion) -> Option<TreeSlice<N>> {
        self.0.get(key).cloned()
    }
}

impl<N> WriteableAccuTreeStore<StateVersion, N> for MemStore<N> {
    fn put_tree_slice(&mut self, key: StateVersion, slice: TreeSlice<N>) {
        self.0.insert(key, slice);
    }
}

fn field<'a>(item: &'a serde_json::Value, name: &str) -> &'a str {
    item[name]
        .as_str()
        .unwrap_or_else(|| panic!("missing {name}"))
}

fn unbase64(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .expect("base64")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut items = Vec::new();
    for path in &args[1..] {
        let page: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("read page")).expect("json");
        items.extend(
            page["transactions"]
                .as_array()
                .expect("transactions")
                .clone(),
        );
    }
    let decode_ids = |item: &serde_json::Value| -> CommittedTransactionIdentifiers {
        let bytes = unbase64(field(item, "identifiers_sbor_base64"));
        scrypto_decode::<VersionedCommittedTransactionIdentifiers>(&bytes)
            .expect("identifiers sbor")
            .fully_update_and_into_latest_version()
    };

    let anchor = decode_ids(&items[0]);
    let anchor_version = StateVersion::of(items[0]["state_version"].as_u64().expect("version"));
    let epoch_start = anchor_version;
    let prev_receipt_root = anchor.resultant_ledger_hashes.receipt_root;
    let prev_txn_root = anchor.resultant_ledger_hashes.transaction_root;
    let mut receipts: MemStore<ReceiptTreeHash> = MemStore::default();
    let mut txns: MemStore<TransactionTreeHash> = MemStore::default();
    let mut checked = 0u64;
    let mut last = anchor_version;
    let mut last_hashes = anchor.resultant_ledger_hashes;
    println!(
        "anchor {anchor_version}: transaction_root {} receipt_root {}",
        anchor.resultant_ledger_hashes.transaction_root,
        anchor.resultant_ledger_hashes.receipt_root
    );

    for item in &items[1..] {
        let version = StateVersion::of(item["state_version"].as_u64().expect("version"));
        assert_eq!(last.next().ok(), Some(version), "gap before {version}");
        let ids = decode_ids(item);

        let raw = RawLedgerTransaction::from_vec(
            unbase64(field(item, "raw_ledger_transaction_base64")),
        );
        // Preparation settings bound sizes only; the hash does not depend on them.
        let prepared = PreparedLedgerTransaction::prepare(&raw, &PreparationSettings::latest())
            .expect("prepare raw");
        assert_eq!(
            prepared.create_hashes().ledger_transaction_hash,
            ids.transaction_hashes.ledger_transaction_hash,
            "ledger transaction hash at {version}"
        );

        let receipt_bytes = unbase64(field(item, "ledger_receipt_sbor_base64"));
        let receipt = scrypto_decode::<VersionedLedgerTransactionReceipt>(&receipt_bytes)
            .expect("receipt sbor")
            .fully_update_and_into_latest_version();
        let leaf = ReceiptTreeHash::from(receipt.get_consensus_receipt().get_hash());

        let factory = EpochAwareAccuTreeFactory::new(epoch_start, last);
        let diff = factory.compute_tree_diff(prev_receipt_root, &receipts, vec![leaf]);
        assert_eq!(
            *diff.slice.root(),
            ids.resultant_ledger_hashes.receipt_root,
            "receipt root at {version}"
        );
        receipts.put_tree_slice(diff.key, diff.slice);

        let txn_leaf = TransactionTreeHash::from(ids.transaction_hashes.ledger_transaction_hash);
        let diff = factory.compute_tree_diff(prev_txn_root, &txns, vec![txn_leaf]);
        assert_eq!(
            *diff.slice.root(),
            ids.resultant_ledger_hashes.transaction_root,
            "transaction root at {version}"
        );
        txns.put_tree_slice(diff.key, diff.slice);

        last = version;
        last_hashes = ids.resultant_ledger_hashes;
        checked += 1;
    }
    println!(
        "last {last}: transaction_root {} receipt_root {}",
        last_hashes.transaction_root, last_hashes.receipt_root
    );
    println!("OK: {checked} versions verified ({epoch_start}..={last}); compare both lines with the signed ledger proofs");
}
