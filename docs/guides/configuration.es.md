# Ajustes del fork

[English](configuration.md) · [Qué cambia este fork](../radixd-fork.es.md) · [Índice de la documentación (en inglés)](../README.md)

Qué hace cada ajuste que este fork añade al nodo y cuánto vale si no lo pones. Los ajustes oficiales no
cambian.

En esta página, *el directorio de la base de datos* es la carpeta `state_manager` que hay dentro de
`db.location`, la propiedad del nodo.

Todos son variables de entorno del nodo menos las dos últimas filas: una propiedad del nodo y una
variable que se lee al compilar. Un número que no se puede leer cuenta como no puesto.

## RocksDB

| Variable | Por defecto | Qué hace |
|---|---|---|
| `RADIXDLT_ROCKSDB_ALL_LEVEL_ZSTD` | activado | Comprime con zstd los ficheros nuevos. `0` deja la compresión por defecto de RocksDB |
| `RADIXDLT_ROCKSDB_BLOCK_CACHE_SIZE_MB` | `2048` | Memoria de la caché que comparten todas las tablas, en MiB. La de recibos tiene la suya |
| `RADIXDLT_ROCKSDB_RECEIPTS_CACHE_SIZE_MB` | `64` | Caché solo para la tabla de recibos, en MiB, con los índices de sus ficheros dentro. `0` devuelve la tabla a la caché común, con sus índices cargados aparte: en mainnet, unos 740 MiB más cuando ya se ha leído la historia |
| `RADIXDLT_ROCKSDB_LARGE_BLOCK_SIZE_KB` | `64` | Tamaño de bloque de las 22 tablas grandes, en KiB. Las otras cuatro usan 4 |
| `RADIXDLT_ROCKSDB_TARGET_FILE_SIZE_MB` | `256` | Tamaño que se busca para los ficheros de las tablas grandes, en MiB. `0` deja el de RocksDB |
| `RADIXDLT_ROCKSDB_MAX_TOTAL_WAL_SIZE_MB` | `1024` | Tamaño del WAL, en MiB, a partir del cual RocksDB vuelca sus tablas para acortarlo |
| `RADIXDLT_ROCKSDB_MAX_OPEN_FILES` | `20000` | Ficheros que RocksDB mantiene abiertos. El límite del proceso (`ulimit -n`) debe ser mayor |
| `RADIXDLT_ROCKSDB_DB_WRITE_BUFFER_SIZE_MB` | sin poner | Memoria de escritura **de cada tabla**, en MiB |
| `RADIXDLT_ROCKSDB_PERIODIC_COMPACTION_HOURS` | sin poner | Los ficheros con más horas que estas se reescriben en segundo plano, y así los datos antiguos toman los ajustes nuevos |
| `RADIX_RUN_FULL_COMPACTION_ONCE` | sin poner | `1` reescribe la base de datos entera en el siguiente arranque (ver abajo) |

La compresión, el tamaño de bloque y el de fichero valen para los ficheros que se escriban desde
entonces; los que ya están en disco cambian según RocksDB los va reescribiendo. Los demás ajustes se
aplican desde el siguiente arranque. Para convertir todos los ficheros de una vez, pon
`RADIX_RUN_FULL_COMPACTION_ONCE=1`:

- El nodo no empieza a trabajar hasta que acaba, y con un ledger grande puede tardar horas. No lo hagas
  en un validador activo.
- RocksDB escribe los ficheros nuevos antes de borrar los viejos, así que deja espacio libre.
- El nodo comprueba que se han sustituido todos los ficheros viejos. Si es así, escribe
  `state_manager_recompression.done` junto al directorio de la base de datos, y los arranques
  siguientes no repiten la reescritura aunque la variable siga puesta. Si no, el log dice
  `recompression INCOMPLETE` y se vuelve a intentar en el siguiente arranque.
- Para repetir la reescritura más adelante, por ejemplo tras cambiar el tamaño de bloque, borra antes
  ese fichero.

## Ajustes de la poda

Solo cuentan si está puesta `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS`. Lee antes
[Borrar el historial antiguo](prune-history.es.md).

| Variable | Por defecto | Qué hace |
|---|---|---|
| `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` | sin poner | **Activa la poda** y dice cuántas épocas de historial se conservan. Vale cualquier número, también `0`; el nodo nunca conserva menos de 8784 |
| `RADIXDLT_HISTORY_PRUNING_ALLOWED_FILE` | `history_pruning_allowed` en el directorio de la base de datos (`<db.location>/state_manager`) | El fichero de permiso |
| `RADIXDLT_HISTORY_PRUNING_BATCH_VERSIONS` | `10000` | Transacciones que se borran en cada lote |
| `RADIXDLT_HISTORY_PRUNING_BATCHES_PER_RUN` | `100` | Lotes de cada pasada, como máximo |
| `RADIXDLT_HISTORY_PRUNING_PAUSE_MS` | `20` | Pausa después de cada lote, en milisegundos |
| `RADIXDLT_HISTORY_PRUNING_INTERVAL_SECS` | `60` | Tiempo entre pasadas, en segundos |

## Otros ajustes

| Ajuste | Por defecto | Qué hace |
|---|---|---|
| `RADIX_NODE_KEYSTORE_PASSWORD_FILE` | sin poner | Fichero con la contraseña del almacén de claves; no cuenta un salto de línea al final. El nodo no arranca si el fichero falta o está vacío, ni si también está puesta `RADIX_NODE_KEYSTORE_PASSWORD` |
| `network.host_ip.verify_with_oracle` (propiedad del nodo) | `true` | Con `false` deja de preguntar a servicios externos si la IP pública configurada es la correcta |
| `RADIXD_LIB_VERSION` (al **compilar** la biblioteca de Rust) | sin poner | El texto que muestra `rn_native_library_info{version="…"}`. Sin él, la versión acaba en `-unlabelled` |
