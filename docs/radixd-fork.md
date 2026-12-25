# What this fork changes

[Español](radixd-fork.es.md) · [Docs index](README.md)

This branch is the official Radix Babylon node, `v1.4.0.0`, with the additions that
[radixd](https://github.com/genkipool/radix-babylon-node-rust) needs from the node it runs.
Consensus, the engine and the peer-to-peer protocol are the official ones. The node can also run
without radixd: this page says what is different then, which settings are new and what each
one can do to your data.

| Your question | Section |
|---|---|
| What is different from the official node? | [Changes](#changes) |
| Can I go back to the official node? | [Going back to the official node](#going-back-to-the-official-node) |
| Which settings are new? | [Settings](#settings) |
| How do I delete old history, and what do I lose? | [History pruning](#history-pruning) |
| How do I read the ledger from the new route? | [The ledger stream](#the-ledger-stream) |
| How do I check a change, or move to a new official release? | [Maintaining the fork](#maintaining-the-fork) |

**Branches.** `radixd-f2` is the one to build; it contains `radixd-f1`, which is kept because older
notes link to it. How to build it and give it to radixd is in
[radixd's architecture page](https://github.com/genkipool/radix-babylon-node-rust/blob/main/docs/ARCHITECTURE.md#the-java-node-fork).

## Changes

Paths in Rust start at `core-rust/`; `state-manager` stands for `state-manager/src` and `core-api`
for `core-api-server/src/core_api`. Paths in Java start at `core/src/main/java/com/radixdlt/`.

On this page, *the database directory* is the `state_manager` folder inside the node's `db.location`.

| Change | Why | Active by default | Where |
|---|---|---|---|
| RocksDB settings: zstd compression, larger blocks and files, one shared cache, a cap on the write-ahead log, at most 10 RocksDB info logs | A smaller database, fewer open files and a cache of known size | Yes | `state-manager/store/rocks_db.rs` |
| Write-ahead logs left in `wal/` by an early version of this fork are moved back into the database directory | The official node only replays the logs it finds there | Yes; does nothing when there is no `wal/` | `state-manager/store/rocks_db.rs` |
| Core API route `/core/stream/ledger-transactions` | Every transaction with its receipt, which the signed ledger proofs cover, on nodes without the local execution index | Yes | `core-api/handlers/stream_ledger_transactions.rs` |
| `410 Gone` for history the node has pruned | The answer was a `500`, or a `400` that did not mention pruning | Yes | `core-api/errors.rs` |
| A sync request from a peer for pruned history is refused at once | The node read a batch of proofs before finding it had nothing to serve | Yes | `state-manager/store/rocks_db.rs` |
| History pruning | Room on disk | **No** | `state-manager/store/history_pruner.rs` |
| Validated protocol updates are remembered, and the rest are evaluated in parallel | A faster start with the same result | Yes | `state-manager/protocol/protocol_state.rs` |
| The external check of the configured public IP runs in the background | Start-up waited for external services | Yes | `p2p/hostip/StandardHostIp.java` |
| The keystore password can come from a file | It does not have to be in the process environment | **No** | `keys/Keys.java` |
| The memory leak detector no longer fails with garbage collectors other than G1 | It failed on every collection; with one it does not know, it now does nothing | Yes | `utils/MemoryLeakDetector.java` |
| The metric `rn_native_library_info` and start-up times in the log | To tell which build is running and where the start spends its time | Yes | `state-manager/metrics.rs`, `state-manager/state_manager.rs` |

Two command-line tools for developers are in `core-rust/state-manager/examples/`:

- `verify_ledger_stream` recomputes the hashes of pages saved from the new route (see
  [The ledger stream](#the-ledger-stream)).
- `prune_copy` prunes a **copy** of a database in one go, to measure and test. Never run it on a
  database in use.

## Going back to the official node

Stop the node, change the program and start it with the same `db.location`.

If you use `RADIX_NODE_KEYSTORE_PASSWORD_FILE`, set `RADIX_NODE_KEYSTORE_PASSWORD` instead before you
start the official node: it does not know the file and could not open the key. With radixd, remove
`keystore_password_file` from `[java]`. The official node ignores the other new settings.

- **A database that was never pruned** opens in either node. Both use the same tables and keep the
  write-ahead log in the same place, and the official node reads files compressed with zstd. It
  writes new files its own way.
- **A pruned database** opens in the official node v1.4.0.0 too. The pruned history does not come
  back: the official node answers requests for it with an error, `400`, or `500` for version 1. If you
  want to be able to go back to the full history, make sure before pruning that you can restore a full
  snapshot. Tested on 25 December 2026, on copies of pruned databases except for the validator:

  | Where | What was done | Result |
  |---|---|---|
  | Stokenet, full node | The official node synced from version 42.15 million to the tip, with a stop and a new start on the way; then this fork opened the same database | Same state, transaction and receipt roots as another node; the fork went on |
  | Mainnet, full node | The same, from version 577.99 million to 580.00 million, stopped and started at the tip | The same, with the official node before and after its restart, and with the fork |
  | Stokenet, validator | The official node validated for 20 minutes on the validator's own database, then the node went back to the fork | No proposal missed among the last 100, checked every minute |

  It has not been tested on a mainnet validator.

The database holds two entries the official node does not know, both in its `extensions_data`
table: the remembered protocol updates and the point the pruner has reached.

An early version of this fork kept the write-ahead logs in `wal/`, where the official node does not
see them. There is nothing to do if radixd runs the node: before each start it puts them back where
every build reads them, and it does not start the node if it cannot. Without radixd, start the current
fork once on such a database before going back; otherwise the latest writes are lost, and on a mainnet
copy the official node stopped with an error 3 seconds after starting.

## Settings

All are environment variables of the node except the last two rows: a node property, and a variable
read when building. A number that cannot be read counts as not set.

### RocksDB

| Variable | Default | What it does |
|---|---|---|
| `RADIXDLT_ROCKSDB_ALL_LEVEL_ZSTD` | on | Compresses new files with zstd. `0` leaves RocksDB's default compression |
| `RADIXDLT_ROCKSDB_BLOCK_CACHE_SIZE_MB` | `2048` | Memory for the cache that all tables share, in MiB |
| `RADIXDLT_ROCKSDB_LARGE_BLOCK_SIZE_KB` | `64` | Block size of the 22 large tables, in KiB. The other four use 4 |
| `RADIXDLT_ROCKSDB_TARGET_FILE_SIZE_MB` | `256` | Target file size of the large tables, in MiB. `0` leaves RocksDB's default |
| `RADIXDLT_ROCKSDB_MAX_TOTAL_WAL_SIZE_MB` | `1024` | Size of the write-ahead log, in MiB, past which RocksDB writes its tables out to shorten it |
| `RADIXDLT_ROCKSDB_MAX_OPEN_FILES` | `20000` | Files RocksDB keeps open. The process limit (`ulimit -n`) must be higher |
| `RADIXDLT_ROCKSDB_DB_WRITE_BUFFER_SIZE_MB` | not set | Write buffer **of each table**, in MiB |
| `RADIXDLT_ROCKSDB_PERIODIC_COMPACTION_HOURS` | not set | Files older than this are rewritten in the background, so old data takes the new settings |
| `RADIX_RUN_FULL_COMPACTION_ONCE` | not set | `1` rewrites the whole database at the next start (see below) |

Compression, block size and target file size shape the files written from then on; the ones already on
disk change as RocksDB rewrites them. The other settings apply from the next start. To convert every
file at once, set `RADIX_RUN_FULL_COMPACTION_ONCE=1`:

- The node does not start working until it ends, which can take hours on a large ledger. Do not do
  it on an active validator.
- RocksDB writes the new files before it deletes the old ones, so leave free space.
- The node checks that every old file was replaced. If so, it writes
  `state_manager_recompression.done` beside the database directory, and later starts skip the
  rewrite even if the variable is still set. If not, the log says `recompression INCOMPLETE` and
  the next start tries again.
- To repeat the rewrite later, for instance after changing the block size, delete that file first.

### Pruning settings

These only matter once `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` is set. Read
[History pruning](#history-pruning) first.

| Variable | Default | What it does |
|---|---|---|
| `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` | not set | **Turns pruning on** and says how many epochs of history to keep. Any number does, `0` included; the node never keeps fewer than 8,784 |
| `RADIXDLT_HISTORY_PRUNING_ALLOWED_FILE` | `history_pruning_allowed` in the database directory (`<db.location>/state_manager`) | The permission file |
| `RADIXDLT_HISTORY_PRUNING_BATCH_VERSIONS` | `10000` | Transactions deleted in each batch |
| `RADIXDLT_HISTORY_PRUNING_BATCHES_PER_RUN` | `100` | Batches in each run, at most |
| `RADIXDLT_HISTORY_PRUNING_PAUSE_MS` | `20` | Pause after each batch, in milliseconds |
| `RADIXDLT_HISTORY_PRUNING_INTERVAL_SECS` | `60` | Time between runs, in seconds |

### Other settings

| Setting | Default | What it does |
|---|---|---|
| `RADIX_NODE_KEYSTORE_PASSWORD_FILE` | not set | File that holds the keystore password; one line break at the end is ignored. The node does not start if the file is missing or empty, or if `RADIX_NODE_KEYSTORE_PASSWORD` is set too |
| `network.host_ip.verify_with_oracle` (node property) | `true` | `false` stops asking external services whether the configured public IP is right |
| `RADIXD_LIB_VERSION` (when **building** the Rust library) | not set | The text that `rn_native_library_info{version="…"}` shows. Without it, the version ends in `-unlabelled` |

## History pruning

Pruning deletes old transactions to free disk space. **What it deletes cannot be recovered from this
node.** It is off by default, and it takes two separate steps to turn on. The space is freed as RocksDB
rewrites its files, not at once.

### Turning it on

1. Set `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` and restart the node.
2. Write a state version in the permission file. The node only deletes transactions **below** that
   version. Without the file it deletes nothing.

With radixd, `radix-cli export verify --allow-pruning=FILE` writes the permission file once it has
checked an exported copy of that history against the node; it needs `--core-api` and `--network` too. Without radixd, write it yourself only after making sure that the history is
kept somewhere else.

Run after run, the node deletes up to the lower of two versions: the one in the file and the one where the kept epochs
begin. For example, with these values:

| | State version |
|---|---:|
| Start of the kept epochs | 5,000,000 |
| Permission file | 3,000,000 |
| **First version still stored** | **3,000,000** |

Deleting the permission file stops pruning at the next run. It does not bring anything back.

### Why it keeps at least 8,784 epochs

A transaction can be valid for up to 8,640 epochs, about 30 days. During that time the node must remember that it
was already committed, or it could be accepted twice. The pruner keeps those epochs and 144 more, about
half a day, as a margin, whatever number is configured.

### What is deleted and what stays

| Deleted below the limit | Kept |
|---|---|
| Transactions, their receipts and their local execution data | The whole current state: balances, components, packages |
| Their hashes, so they cannot be looked up by hash | The signed ledger proofs: pruning does not touch them |
| The transaction and receipt accumulator data | The epoch-change receipts that the node reads when it starts |

After pruning, the node:

- answers `410 Gone` when the Core API is asked for a deleted transaction on
  `/core/stream/transactions`, `/core/stream/ledger-transactions`,
  `/core/lts/stream/transaction-outcomes` or `/core/lts/stream/account-transaction-outcomes`; the
  message gives the first version it still has. Asked from that version, `/core/stream/transactions`
  leaves out `previous_state_identifiers`, which were deleted;
- cannot help other nodes sync the part it deleted.

Each batch is deleted in a single atomic write that also records the point reached. If the node
stops half way, it goes on from there.

### Watching it

After every run the node writes `history_pruning_status.json` beside the permission file.
`radix-cli storage status` shows it.

| Field | Meaning |
|---|---|
| `schema` | Format of the file: `1` |
| `keep_epochs` | Epochs kept, once the minimum is applied |
| `first_kept_version` | First version still stored |
| `floor` | Version where the kept epochs begin; `null` while the ledger is shorter than that |
| `allowed` | Version in the permission file; `null` when the file is missing or cannot be read |
| `last_prune` | Transactions, milliseconds and Unix time of the last run that deleted something; `null` if none has since the node started |
| `updated_unix` | Unix time of the last run |

## The ledger stream

`POST /core/stream/ledger-transactions` returns transactions in order from a state version, from
the tables that every node keeps. The official `/core/stream/transactions` needs the local
transaction execution index; this route does not.

```sh
curl -s http://127.0.0.1:3333/core/stream/ledger-transactions \
  -H 'Content-Type: application/json' \
  -d '{"network":"mainnet","from_state_version":1,"limit":100}'
```

- `limit` goes from 1 to 1,000. A page ends earlier once it passes 15 MiB.
- `next_state_version` says where the next page starts. It is absent when the page reached the top of
  the ledger.
- Each transaction carries `raw_ledger_transaction_base64`, `ledger_receipt_sbor_base64` and
  `identifiers_sbor_base64`, in standard base64: the stored data from which the hashes that the
  validators sign can be worked out again.
- A reader that works out those hashes and compares them with the signed proofs from
  `/core/stream/proofs` does not have to trust the node.

`verify_ledger_stream` does the part of the hashes:

```sh
cd core-rust
cargo run -p state-manager --example verify_ledger_stream -- page1.json page2.json
```

The pages must be in order, belong to one epoch and start at the transaction that ended the epoch
before. The tool stops at the first hash that does not match, and prints the first and last roots.
It does **not** check signatures: comparing those roots with the signed proofs is up to you.

| Status | When |
|---|---|
| `400` | Another network, a `limit` out of range or a `from_state_version` below 1 |
| `410` | The version was pruned |
| `500` | The stored tables do not agree with each other |

The full definition is in
[`core-api-schema.yaml`](../core-rust/core-api-server/core-api-schema.yaml).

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
| `stream_ledger_transactions_tests.rs` | Page limits, the next page, pruned history, and that a storage error is not returned as a short page |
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
   as in [The ledger stream](#the-ledger-stream).
