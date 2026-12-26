# Go back to the official node

[Español](return-to-the-official-node.es.md) · [What this fork changes](../radixd-fork.md) · [Docs index](../README.md)

How to change this fork for the official node on the same database, and what was tested.

## What to do

Stop the node, change the program and start it with the same `db.location`.

If you use `RADIX_NODE_KEYSTORE_PASSWORD_FILE`, set `RADIX_NODE_KEYSTORE_PASSWORD` instead before you
start the official node: it does not know the file and could not open the key. The official node
ignores the other new settings.

With radixd, remove `keystore_password_file` from `[java]` and set `index.enabled = false`: the
official node cannot feed radixd's index, so its Gateway-compatible API stops.

## What happens to the database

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

## Databases from an early version of this fork

An early version of this fork kept the write-ahead logs in `wal/`, where the official node does not
see them. There is nothing to do if radixd runs the node: before each start it puts them back where
every build reads them, and it does not start the node if it cannot. Without radixd, start the current
fork once on such a database before going back; otherwise the latest writes are lost, and on a mainnet
copy the official node stopped with an error 3 seconds after starting.
