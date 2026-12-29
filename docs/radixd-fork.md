# What this fork changes

[Español](radixd-fork.es.md) · [Docs index](README.md)

This branch is the official Radix Babylon node, `v1.4.0.0`, with the additions that
[radixd](https://github.com/genkipool/radix-babylon-node-rust) needs from the node it runs.
Consensus, the engine and the peer-to-peer protocol are the official ones. The node can also run
without radixd. This page lists what is different from the official node, and the guides explain how to
use the fork.

| Your question | Where |
|---|---|
| What is different from the official node? | [Changes](#changes) |
| Which faults of the official node does it fix? | [Faults found in the official node](official-node-faults.md) |
| How do I download or build it? | [Download or build the fork](guides/build.md) |
| How do I check that a release comes from this code? | [The same files as a release](guides/build.md#the-same-files-as-a-release) |
| Can I go back to the official node? | [Go back to the official node](guides/return-to-the-official-node.md) |
| Which settings are new? | [Settings of the fork](guides/configuration.md) |
| How do I delete old history, and what do I lose? | [Delete old history](guides/prune-history.md) |
| How do I read the ledger from the new route? | [Read the ledger from a node](guides/read-the-ledger.md) |
| How do I check a change, or move to a new official release? | [Maintaining the fork](#maintaining-the-fork) |

**Branches.** Build the default branch of the repository, which is always the newest. Each phase of
radixd's development has a branch of its own (`radixd-f1`, `radixd-f2` and so on), and each branch
contains all the earlier ones. The earlier branches are kept because older pages link to them.

## Changes

Paths in Rust start at `core-rust/`; `state-manager` stands for `state-manager/src` and `core-api`
for `core-api-server/src/core_api`. Paths in Java start at `core/src/main/java/com/radixdlt/`.

On this page, *the database directory* is the `state_manager` folder inside the node's `db.location`.

| Change | Why | Active by default | Where |
|---|---|---|---|
| RocksDB settings: zstd compression, larger blocks and files, one shared cache and a small one for the receipts, a cap on the write-ahead log, at most 10 RocksDB info logs | A smaller database, fewer open files and a cache of known size | Yes | `state-manager/store/rocks_db.rs` |
| Write-ahead logs left in `wal/` by an early version of this fork are moved back into the database directory | The official node only replays the logs it finds there | Yes; does nothing when there is no `wal/` | `state-manager/store/rocks_db.rs` |
| Core API route `/core/stream/ledger-transactions` | Every transaction with its receipt, which the signed ledger proofs cover, on nodes without the local execution index | Yes | `core-api/handlers/stream_ledger_transactions.rs` |
| `410 Gone` for history the node has pruned | The answer was a `500`, or a `400` that did not mention pruning | Yes | `core-api/errors.rs` |
| A sync request from a peer for pruned history is refused at once | The node read a batch of proofs before finding it had nothing to serve | Yes | `state-manager/store/rocks_db.rs` |
| Rows of the local execution index written by v1.2.0.x are read | `/core/stream/transactions` answered `500` for some old transactions, such as the protocol updates that a node committed while running v1.2.0.x ([fault N2](official-node-faults.md#n2-corestreamtransactions-answers-500-for-some-old-protocol-updates)) | Yes | `state-manager/store/local_execution_codec.rs` |
| Old transactions can be deleted, keeping the latest epochs ([Delete old history](guides/prune-history.md)) | The database takes less room on disk | **No** | `state-manager/store/history_pruner.rs` |
| Validated protocol updates are remembered, and the rest are evaluated in parallel | A faster start with the same result | Yes | `state-manager/protocol/protocol_state.rs` |
| The external check of the configured public IP runs in the background | Start-up waited for external services | Yes | `p2p/hostip/StandardHostIp.java` |
| The keystore password can come from a file | The password does not have to be in the process environment | **No** | `keys/Keys.java` |
| The memory leak detector no longer fails with garbage collectors other than G1 | It failed on every collection ([fault N1](official-node-faults.md#n1-the-memory-leak-detector-fails-unless-java-uses-the-g1-garbage-collector)) | Yes | `utils/MemoryLeakDetector.java` |
| The metric `rn_native_library_info` and start-up times in the log | To tell which build is running and where the start spends its time | Yes | `state-manager/metrics.rs`, `state-manager/state_manager.rs` |

Two command-line tools for developers are in `core-rust/state-manager/examples/`:

- `verify_ledger_stream` recomputes the hashes of pages saved from the new route (see
  [Read the ledger from a node](guides/read-the-ledger.md)).
- `prune_copy` prunes a **copy** of a database in one go, to measure and test. Never run it on a
  database in use.

## Maintaining the fork

### Checking a change

Gradle needs Java 17 here: if your default Java is newer, set `JAVA_HOME` to a Java 17 installation.

```sh
(cd core-rust && cargo test -p state-manager -p core-api-server)
./gradlew :core:test --tests '*KeysPasswordTest' --tests '*MemoryLeakDetectorTest'
```

| Test | What it protects |
|---|---|
| `history_pruner_tests.rs` | The minimum of kept epochs, atomic batches, repeating a batch safely, and that nothing is deleted without permission |
| `wal_relocation_tests` (in `rocks_db.rs`) | That the official layout reads the latest writes made by this fork |
| `receipts_cache_tests` (in `rocks_db.rs`) | That only the receipts table limits the memory of its indexes; the tables that execution reads keep theirs loaded |
| `stream_ledger_transactions_tests.rs` | Page limits, the next page, pruned history, and that a storage error is not returned as a short page |
| `local_execution_codec_tests.rs` | That three rows a mainnet node wrote with v1.2.0.x are read, that no field is lost in either of the two old formats, and that a damaged row is still refused |
| Tests in `stream_transactions.rs` | That a pruned node answers from the first version it still has |
| Tests in `protocol_state.rs` | That what is remembered of a protocol update is only used on the same network and configuration |
| `KeysPasswordTest`, `MemoryLeakDetectorTest` | The password file, and the old-generation pool of the G1 and serial collectors |

### Moving to a new official release

1. Take the changes to the new tag: `git rebase --onto <new tag> v1.4.0.0`.
2. Drop every change the official release already includes.
3. Look at the list of tables, `ALL_STATE_MANAGER_COLUMN_FAMILIES`. For each new one, decide whether
   it is one of the large tables and whether pruning must delete from it.
4. Check that the longest validity of a transaction (`max_epoch_range`) is still 8,640 epochs. If it
   grew, `INTENT_REPLAY_EPOCHS` must grow with it.
5. If the way protocol updates are evaluated changed, change `READINESS_CACHE_FORMAT`, so that what
   was remembered before is not used.
6. Run the checks above, start the node on a copy of a database and check pages of the ledger stream
   as in [Read the ledger from a node](guides/read-the-ledger.md).
