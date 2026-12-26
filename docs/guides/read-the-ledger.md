# Read the ledger from a node

[Español](read-the-ledger.es.md) · [What this fork changes](../radixd-fork.md) · [Docs index](../README.md)

How to read every transaction with its receipt from the route this fork adds, and check the hashes.

## The route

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

## Check the hashes

`verify_ledger_stream` does the part of the hashes:

```sh
cd core-rust
cargo run -p state-manager --example verify_ledger_stream -- page1.json page2.json
```

The pages must be in order, belong to one epoch and start at the transaction that ended the epoch
before. The tool stops at the first hash that does not match, and prints the first and last roots.
It does **not** check signatures: comparing those roots with the signed proofs is up to you.

## Errors

| Status | When |
|---|---|
| `400` | Another network, a `limit` out of range or a `from_state_version` below 1 |
| `410` | The version was pruned |
| `500` | The stored tables do not agree with each other |

The full definition is in
[`core-api-schema.yaml`](../../core-rust/core-api-server/core-api-schema.yaml).
