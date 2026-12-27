# Settings of the fork

[Español](configuration.es.md) · [What this fork changes](../radixd-fork.md) · [Docs index](../README.md)

What each setting that this fork adds to the node does, and its default. The official settings are unchanged.

On this page, *the database directory* is the `state_manager` folder inside the node's `db.location`.

All are environment variables of the node except the last two rows: a node property, and a variable
read when building. A number that cannot be read counts as not set.

## RocksDB

| Variable | Default | What it does |
|---|---|---|
| `RADIXDLT_ROCKSDB_ALL_LEVEL_ZSTD` | on | Compresses new files with zstd. `0` leaves RocksDB's default compression |
| `RADIXDLT_ROCKSDB_BLOCK_CACHE_SIZE_MB` | `2048` | Memory for the cache that all tables share, in MiB. The receipts table has its own |
| `RADIXDLT_ROCKSDB_RECEIPTS_CACHE_SIZE_MB` | `64` | Cache of the receipts table alone, in MiB, with the indexes of its files inside. `0` puts the table back in the shared cache, with its indexes loaded outside it: some 740 MiB more on mainnet once the history has been read |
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

## Pruning settings

These only matter once `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` is set. Read
[Delete old history](prune-history.md) first.

| Variable | Default | What it does |
|---|---|---|
| `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` | not set | **Turns pruning on** and says how many epochs of history to keep. Any number does, `0` included; the node never keeps fewer than 8,784 |
| `RADIXDLT_HISTORY_PRUNING_ALLOWED_FILE` | `history_pruning_allowed` in the database directory (`<db.location>/state_manager`) | The permission file |
| `RADIXDLT_HISTORY_PRUNING_BATCH_VERSIONS` | `10000` | Transactions deleted in each batch |
| `RADIXDLT_HISTORY_PRUNING_BATCHES_PER_RUN` | `100` | Batches in each run, at most |
| `RADIXDLT_HISTORY_PRUNING_PAUSE_MS` | `20` | Pause after each batch, in milliseconds |
| `RADIXDLT_HISTORY_PRUNING_INTERVAL_SECS` | `60` | Time between runs, in seconds |

## Other settings

| Setting | Default | What it does |
|---|---|---|
| `RADIX_NODE_KEYSTORE_PASSWORD_FILE` | not set | File that holds the keystore password; one line break at the end is ignored. The node does not start if the file is missing or empty, or if `RADIX_NODE_KEYSTORE_PASSWORD` is set too |
| `network.host_ip.verify_with_oracle` (node property) | `true` | `false` stops asking external services whether the configured public IP is right |
| `RADIXD_LIB_VERSION` (when **building** the Rust library) | not set | The text that `rn_native_library_info{version="…"}` shows. Without it, the version ends in `-unlabelled` |
