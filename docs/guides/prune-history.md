# Delete old history

[Español](prune-history.es.md) · [What this fork changes](../radixd-fork.md) · [Docs index](../README.md)

How to make the node delete old transactions, what you lose and how to follow it. The variables that
tune it are in [Settings of the fork](configuration.md#pruning-settings).

Pruning deletes old transactions to free disk space. **What it deletes cannot be recovered from this
node.** It is off by default, and it takes two separate steps to turn on. The space is freed as RocksDB
rewrites its files, not at once.

## Turning it on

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

## Why it keeps at least 8,784 epochs

A transaction can be valid for up to 8,640 epochs, about 30 days. During that time the node must remember that it
was already committed, or it could be accepted twice. The pruner keeps those epochs and 144 more, about
half a day, as a margin, whatever number is configured.

## What is deleted and what stays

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

## Watching it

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
