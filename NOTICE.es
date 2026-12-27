babylon-node, el fork que ejecuta radixd

English: NOTICE

Esta es una versión modificada de babylon-node v1.4.0.0. Se publica con la Licencia Radix, versión
1.0 (ver LICENSE). Lo que cambia está en docs/radixd-fork.es.md.

Contiene código de:

- babylon-node (Radix Publishing Limited), Licencia Radix 1.0
  https://github.com/radixdlt/babylon-node
- babylon-rocksdb-tuning (linuxx5046), un parche para babylon-node v1.4.0.0. La mayor parte de su
  código está en core-rust/state-manager/src/store/rocks_db.rs, con cambios posteriores: compresión
  zstd, bloques más grandes, una caché de bloques compartida y un registro de escritura (WAL)
  acotado. Su repositorio no indica licencia propia
  https://github.com/linuxx5046/babylon-rocksdb-tuning
