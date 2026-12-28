# Faults found in the official node

[Español](official-node-faults.es.md) · [What this fork changes](radixd-fork.md) · [Docs index](README.md)

This page lists the faults that we found in the official Radix Babylon node, `v1.4.0.0`, while building
and running this fork: what you see, why it happens, how this fork fixes it and what you can do if you
run the official node.

A fault is listed only when we saw it happen and found its cause in the official code. What we checked
and is not a fault is [at the end](#checked-and-not-faults).

| Fault | What you see | Who it affects | In this fork |
|---|---|---|---|
| [N1](#n1-the-memory-leak-detector-fails-unless-java-uses-the-g1-garbage-collector) | A `NullPointerException` from `MemoryLeakDetector` on the node's standard error at every garbage collection | Nodes whose Java does not use the G1 garbage collector, such as those with one CPU | Fixed in `fcb7786e5b` |
| [N2](#n2-corestreamtransactions-answers-500-for-some-old-protocol-updates) | `/core/stream/transactions` answers `500` for certain old transactions, above all protocol updates | Nodes with the local execution index that committed a protocol update while running v1.2.0.x or, according to the code, any transaction while running v1.2.0.1 or v1.2.0.2 | Fixed in `984477743e` and `87b677d979` |

The faults of the official Gateway are in the
[radixd repository](https://github.com/genkipool/radix-babylon-node-rust/blob/main/docs/OFFICIAL-ISSUES.md).

## N1: the memory leak detector fails unless Java uses the G1 garbage collector

**What you see.** At every garbage collection, Java prints a `NullPointerException` with its stack
trace, thrown by `MemoryLeakDetector`. It goes to the node's standard error, which `docker logs` or
`journalctl` show, and not to `logs/radixdlt-core.log`. We saw it every minute on a Stokenet validator
with one CPU. The node keeps working, but the detector never warns of a memory leak.

**Cause.** The detector reads how full the old generation is, the part of Java's memory where long-lived
objects are kept. It looks for that part only by the name that the G1 collector gives it, `G1 Old Gen`.
On a machine with one CPU or little memory, Java picks the serial collector, which calls it `Tenured
Gen`. The detector finds nothing under the name it looks for, and it fails when it tries to read how
full that part is. The code is in `core/src/main/java/com/radixdlt/utils/MemoryLeakDetector.java`.

**Fix in this fork.** The detector knows the names that the G1, serial and parallel collectors use (`G1
Old Gen`, `Tenured Gen`, `PS Old Gen`) and that of generational ZGC, which exists from Java 21 on (`ZGC
Old Generation`). With any other collector, including the ZGC of Java 17, it does nothing. We ran the
detector on its own with Java 17 and the serial, parallel, G1 and ZGC collectors: the official one
throws the exception with all but G1; this fork's, with none.

**With the official node.** Adding `-XX:+UseG1GC` to the node's Java options makes Java use G1, the
collector whose name the detector knows. With G1 the exception does not appear: we checked it with the
detector on its own, on Java 17 and one CPU, not on a whole node.

## N2: `/core/stream/transactions` answers `500` for some old protocol updates

**What you see.** On a mainnet node whose database holds records written by v1.2.0.x, asking
`/core/stream/transactions` with `from_state_version` 45746678, 92004927 or 92004930, and `limit` 1,
gave this answer whichever formats were asked for:

```
500 {"error_type":"Basic","code":500,"message":"Unexpected server error"}
```

Those three transactions are protocol updates. Any page that includes one of them fails too, whatever
version it starts at. According to the code, `/core/lts/stream/transaction-outcomes` fails in the same
way, because it reads the same rows; we have not tested that route.

**Cause.** The node keeps a record of what each transaction did, the local execution index. It is on
unless `db.local_transaction_execution_index.enable` is `false`. A protocol update can change the
settings that the Radix Engine starts with. Version v1.2.0.x recorded such a change as
`BootLoader(kind)`; since v1.2.1, each kind of setting has a name of its own. The format of the record
changed, but its version number did not. A later node therefore reads an old record as if it were a new
one, cannot decode it, fails and answers `500`.

We saw this fault on a node running this fork before the fix. The format of the local execution index is
the official node's; this fork had not changed it.

According to the code, v1.2.0.1 and v1.2.0.2 also wrote one more costing parameter,
`abort_when_loan_repaid`, in the record of every transaction. `/core/stream/transactions` therefore fails
for every transaction that a node committed while running v1.2.0.1 or v1.2.0.2, not only for protocol
updates. We have not seen a database with such records. Those two versions have a tag in the official
repository, but no release on GitHub.

**Fix in this fork.** When a record cannot be decoded in the current format, the node reads it in the
formats of v1.2.0.x: that of v1.2.0.3 and v1.2.0.4, and that of v1.2.0.1 and v1.2.0.2. The database is
not rewritten. The code is in
`core-rust/state-manager/src/store/local_execution_codec.rs`. Its tests use the records of those three
transactions, and the mainnet node now answers `200` for all three. For v1.2.0.1 and v1.2.0.2, the tests
use those same records with the extra parameter added.

**With the official node.** To read the ledger without one of those transactions, make two requests. For
example, to skip 45746678, the first asks for a page that ends at 45746677 and the second for a page
that starts at 45746679. According to the code, both requests work; we have not tested them. The skipped
transaction cannot be read this way.

According to the code, a node that commits those protocol updates while running v1.2.1 or later does not
have the fault. Syncing a new database from the start with a current release therefore avoids the fault;
we have not synced one to check.

## Checked and not faults

- **The node keeps tens of thousands of files open.** A mainnet node had 42,058 files open, with a limit
  of 65,536; 36,448 of them held transaction receipts. The official node writes many small files, so the
  number grows with the ledger. A process that reaches the limit cannot open any more files, so raise
  the limit in time: `LimitNOFILE` in a systemd service, `ulimits.nofile` in Docker Compose. This fork
  keeps at most 20,000 database files open and writes larger ones: on that same node, once the whole
  database had been rewritten, the number of open files fell to 1,786. [Settings of the
  fork](guides/configuration.md) says how to rewrite it.
- **`/core/stream/transactions` refuses to answer when the local execution index is off.** This is
  intended: the answer is a `400` that says the index is needed, and that turning it on means deleting
  the ledger and syncing again. The route `/core/stream/ledger-transactions` of this fork [does not need
  that index](guides/read-the-ledger.md).
