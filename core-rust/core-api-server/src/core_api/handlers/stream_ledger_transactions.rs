//! N10a: a bounded stream of committed transactions with their on-ledger receipts, from the column
//! families every node has. Unlike `/stream/transactions` it needs no local-execution index, so a
//! node never has to resync to feed an indexer.
//!
//! Everything is returned as canonical SBOR (hex), exactly what consensus hashes: the reader can
//! recompute each `ConsensusReceipt` hash and check it against the receipt accumulator root that
//! the signed ledger proofs carry (`/stream/proofs`). The node is not trusted for the content.

use crate::prelude::*;
use serde::{Deserialize, Serialize};

/// The most transactions one page may ask for.
const MAX_LIMIT: u32 = 1000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StreamLedgerTransactionsRequest {
    network: String,
    /// First state version to return (>= 1).
    from_state_version: i64,
    /// At most this many transactions (1..=1000); a page also ends past a byte cap.
    limit: u32,
}

#[derive(Debug, Serialize)]
pub(crate) struct LedgerTransactionItem {
    state_version: i64,
    /// `RawLedgerTransaction` bytes.
    raw_ledger_transaction_hex: String,
    /// SBOR of `VersionedLedgerTransactionReceipt`: outcome, state changes, application events.
    ledger_receipt_sbor_hex: String,
    /// SBOR of `VersionedCommittedTransactionIdentifiers`: hashes, resultant ledger hashes and
    /// proposer timestamp.
    identifiers_sbor_hex: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct StreamLedgerTransactionsResponse {
    from_state_version: i64,
    max_ledger_state_version: i64,
    /// Where the next page starts; absent when this page reached the top of the ledger.
    next_state_version: Option<i64>,
    transactions: Vec<LedgerTransactionItem>,
}

#[tracing::instrument(skip(state))]
pub(crate) async fn handle_stream_ledger_transactions(
    state: State<CoreApiState>,
    Json(request): Json<StreamLedgerTransactionsRequest>,
) -> Result<Json<StreamLedgerTransactionsResponse>, ResponseError<()>> {
    assert_matching_network(&request.network, &state.network)?;
    let from_state_version = extract_state_version(request.from_state_version)
        .map_err(|err| err.into_response_error("from_state_version"))?;
    if request.limit == 0 || request.limit > MAX_LIMIT {
        return Err(client_error(format!("limit must be in 1..={MAX_LIMIT}")));
    }

    let database = state.state_manager.database.snapshot();
    reject_pruned(database.deref(), from_state_version)?;
    let max_state_version = database.max_state_version();
    let mut transactions = Vec::new();
    let mut total_bytes = 0usize;
    let mut last = None;
    for item in database
        .get_ledger_transaction_bundle_iter(from_state_version)
        .take(request.limit as usize)
    {
        let bundle = item.map_err(|inconsistency| {
            tracing::error!(?inconsistency, "ledger store inconsistency while streaming");
            server_error("The ledger store is inconsistent at the requested range")
        })?;
        let receipt = scrypto_encode(&VersionedLedgerTransactionReceipt::from(
            bundle.ledger_receipt,
        ))
        .map_err(|_| server_error("Could not encode a ledger receipt"))?;
        let identifiers = scrypto_encode(&VersionedCommittedTransactionIdentifiers::from(
            bundle.identifiers,
        ))
        .map_err(|_| server_error("Could not encode transaction identifiers"))?;
        let entry = LedgerTransactionItem {
            state_version: to_api_state_version(bundle.state_version)?,
            raw_ledger_transaction_hex: to_hex(bundle.raw.as_slice()),
            ledger_receipt_sbor_hex: to_hex(receipt),
            identifiers_sbor_hex: to_hex(identifiers),
        };
        total_bytes += entry.raw_ledger_transaction_hex.len()
            + entry.ledger_receipt_sbor_hex.len()
            + entry.identifiers_sbor_hex.len();
        last = Some(bundle.state_version);
        transactions.push(entry);
        if total_bytes > CAP_BATCH_RESPONSE_WHEN_ABOVE_BYTES {
            break;
        }
    }

    let next_state_version = match last {
        Some(v) if v < max_state_version => Some(to_api_state_version(
            v.next()
                .map_err(|_| server_error("State version overflow"))?,
        )?),
        _ => None,
    };
    Ok(Json(StreamLedgerTransactionsResponse {
        from_state_version: to_api_state_version(from_state_version)?,
        max_ledger_state_version: to_api_state_version(max_state_version)?,
        next_state_version,
        transactions,
    }))
}
