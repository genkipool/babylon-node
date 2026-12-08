use super::*;
use axum::response::IntoResponse;

fn status(err: ResponseError<()>) -> StatusCode {
    err.into_response().status()
}

fn item(
    version: u64,
    bytes: usize,
) -> Result<(StateVersion, LedgerTransactionItem), ResponseError<()>> {
    Ok((
        StateVersion::of(version),
        LedgerTransactionItem {
            state_version: version as i64,
            raw_ledger_transaction_base64: "a".repeat(bytes),
            ledger_receipt_sbor_base64: String::new(),
            identifiers_sbor_base64: String::new(),
        },
    ))
}

fn versions(page: &[LedgerTransactionItem]) -> Vec<i64> {
    page.iter().map(|t| t.state_version).collect()
}

#[test]
fn the_limit_is_one_to_a_thousand() {
    assert_eq!(status(check_limit(0).unwrap_err()), StatusCode::BAD_REQUEST);
    assert_eq!(
        status(check_limit(1001).unwrap_err()),
        StatusCode::BAD_REQUEST
    );
    assert!(check_limit(1).is_ok() && check_limit(1000).is_ok());
}

#[test]
fn a_page_below_the_top_says_where_the_next_starts() {
    let items = (5..=20).map(|v| item(v, 1));
    let (page, next) = paginate(items, 3, 1000, StateVersion::of(20)).unwrap();
    assert_eq!(versions(&page), vec![5, 6, 7]);
    assert_eq!(next, Some(StateVersion::of(8)));
}

#[test]
fn the_top_of_the_ledger_ends_the_stream() {
    let items = (18..=20).map(|v| item(v, 1));
    let (page, next) = paginate(items, 10, 1000, StateVersion::of(20)).unwrap();
    assert_eq!(versions(&page), vec![18, 19, 20]);
    assert_eq!(next, None);
    let (page, next) = paginate(std::iter::empty(), 10, 1000, StateVersion::of(20)).unwrap();
    assert!(page.is_empty() && next.is_none());
}

#[test]
fn the_byte_cap_ends_a_page_after_the_item_that_crosses_it() {
    let items = (1..=10).map(|v| item(v, 40));
    let (page, next) = paginate(items, 10, 100, StateVersion::of(10)).unwrap();
    assert_eq!(versions(&page), vec![1, 2, 3]);
    assert_eq!(next, Some(StateVersion::of(4)));
    // At the cap exactly, the page goes on.
    let items = (1..=10).map(|v| item(v, 50));
    let (page, _) = paginate(items, 10, 100, StateVersion::of(10)).unwrap();
    assert_eq!(versions(&page), vec![1, 2, 3]);
}

#[test]
fn a_damaged_store_is_an_error_not_a_short_page() {
    let items = vec![item(1, 1), Err(server_error("damaged")), item(3, 1)];
    let err = paginate(items.into_iter(), 10, 1000, StateVersion::of(3)).unwrap_err();
    assert_eq!(status(err), StatusCode::INTERNAL_SERVER_ERROR);
}

/// A store whose history starts at `first`.
struct Pruned(Option<StateVersion>);

impl IterableTransactionStore for Pruned {
    fn get_committed_transaction_bundle_iter(
        &self,
        _: StateVersion,
    ) -> Box<dyn Iterator<Item = CommittedTransactionBundle> + '_> {
        Box::new(std::iter::empty())
    }
    fn get_ledger_transaction_bundle_iter(
        &self,
        _: StateVersion,
    ) -> Box<dyn Iterator<Item = Result<LedgerTransactionBundle, StoreInconsistency>> + '_> {
        Box::new(std::iter::empty())
    }
    fn get_first_stored_transaction_version(&self) -> Option<StateVersion> {
        self.0
    }
}

#[test]
fn history_below_the_prune_floor_is_gone_and_says_where_it_starts() {
    let store = Pruned(Some(StateVersion::of(100)));
    let err = reject_pruned::<(), _>(&store, StateVersion::of(99)).unwrap_err();
    assert!(format!("{err:?}").contains("state version 100"));
    assert_eq!(status(err), StatusCode::GONE);
    assert!(reject_pruned::<(), _>(&store, StateVersion::of(100)).is_ok());
    assert!(reject_pruned::<(), _>(&Pruned(None), StateVersion::of(1)).is_ok());
}

#[test]
fn the_top_of_the_ledger_has_no_next_state_version_key() {
    let page = |next| StreamLedgerTransactionsResponse {
        from_state_version: 5,
        max_ledger_state_version: 9,
        next_state_version: next,
        transactions: Vec::new(),
    };
    let at_top = serde_json::to_value(page(None)).unwrap();
    assert!(at_top.get("next_state_version").is_none(), "{at_top}");
    let below = serde_json::to_value(page(Some(7))).unwrap();
    assert_eq!(below["next_state_version"], 7);
}

#[test]
fn bytes_travel_as_padded_standard_base64_and_come_back_whole() {
    use base64::Engine as _;
    let every_byte: Vec<u8> = (0..=255).collect();
    for len in [0, 1, 2, 3, 255, 256] {
        let text = to_base64(&every_byte[..len]);
        assert_eq!(text.len(), len.div_ceil(3) * 4);
        let back = base64::engine::general_purpose::STANDARD
            .decode(&text)
            .unwrap();
        assert_eq!(back, &every_byte[..len]);
    }
    assert_eq!(to_base64([0xfb, 0xff]), "+/8=");
}
