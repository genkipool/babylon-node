# Qué cambia este fork

[English](radixd-fork.md) · [Índice de la documentación (en inglés)](README.md)

Esta rama es el nodo oficial de Radix Babylon, `v1.4.0.0`, con lo que
[radixd](https://github.com/genkipool/radix-babylon-node-rust) necesita del nodo que ejecuta. El
consenso, el motor y el protocolo entre nodos son los oficiales. El nodo también funciona sin radixd:
esta página cuenta en qué se diferencia entonces, qué ajustes nuevos hay y qué puede hacer cada uno
con tus datos.

| Tu pregunta | Sección |
|---|---|
| ¿En qué se diferencia del nodo oficial? | [Cambios](#cambios) |
| ¿Puedo volver al nodo oficial? | [Volver al nodo oficial](#volver-al-nodo-oficial) |
| ¿Qué ajustes nuevos hay? | [Ajustes](#ajustes) |
| ¿Cómo borro el historial antiguo y qué pierdo? | [Poda del historial](#poda-del-historial) |
| ¿Cómo leo el ledger con la ruta nueva? | [La lectura del ledger](#la-lectura-del-ledger) |
| ¿Cómo compruebo un cambio o paso a una versión oficial nueva? | [Mantener el fork](#mantener-el-fork) |

**Ramas.** La que hay que compilar es `radixd-f2`; contiene a `radixd-f1`, que se conserva porque hay
notas antiguas que la enlazan. Cómo compilarla y dársela a radixd está en la
[página de arquitectura de radixd](https://github.com/genkipool/radix-babylon-node-rust/blob/main/docs/ARCHITECTURE.es.md#el-fork-del-nodo-java).

## Cambios

Las rutas de Rust empiezan en `core-rust/`; `state-manager` abrevia `state-manager/src` y `core-api`,
`core-api-server/src/core_api`. Las de Java empiezan en `core/src/main/java/com/radixdlt/`.

En esta página, *el directorio de la base de datos* es la carpeta `state_manager` que hay dentro de
`db.location`, la propiedad del nodo.

| Cambio | Para qué | Activo de serie | Dónde |
|---|---|---|---|
| Ajustes de RocksDB: compresión zstd, bloques y ficheros más grandes, una sola caché compartida, un tope al registro de escritura (WAL) y 10 logs informativos de RocksDB como máximo | Una base de datos más pequeña, menos ficheros abiertos y una caché de tamaño conocido | Sí | `state-manager/store/rocks_db.rs` |
| Los WAL que una versión antigua de este fork dejó en `wal/` vuelven al directorio de la base de datos | El nodo oficial solo aplica los que encuentra ahí | Sí; no hace nada si no hay `wal/` | `state-manager/store/rocks_db.rs` |
| Ruta `/core/stream/ledger-transactions` en la Core API | Cada transacción con su recibo, que las pruebas firmadas del ledger cubren, en nodos sin el índice de ejecución local | Sí | `core-api/handlers/stream_ledger_transactions.rs` |
| `410 Gone` para el historial que el nodo ha podado | Antes se respondía `500`, o un `400` que no hablaba de la poda | Sí | `core-api/errors.rs` |
| Si otro nodo pide sincronizar historial podado, se le rechaza al momento | El nodo leía un lote de pruebas antes de ver que no tenía nada que servir | Sí | `state-manager/store/rocks_db.rs` |
| Poda del historial | Espacio en disco | **No** | `state-manager/store/history_pruner.rs` |
| Las actualizaciones de protocolo ya validadas se recuerdan, y el resto se evalúan en paralelo | Un arranque más rápido con el mismo resultado | Sí | `state-manager/protocol/protocol_state.rs` |
| La comprobación externa de la IP pública configurada se hace en segundo plano | El arranque esperaba a servicios externos | Sí | `p2p/hostip/StandardHostIp.java` |
| La contraseña del almacén de claves puede venir de un fichero | No hace falta que esté en el entorno del proceso | **No** | `keys/Keys.java` |
| El detector de fugas de memoria ya no falla con recolectores de basura distintos de G1 | Fallaba en cada recolección; ahora, con uno que no conoce, no hace nada | Sí | `utils/MemoryLeakDetector.java` |
| La métrica `rn_native_library_info` y los tiempos de arranque en el log | Saber qué compilación se ejecuta y en qué se va el arranque | Sí | `state-manager/metrics.rs`, `state-manager/state_manager.rs` |

En `core-rust/state-manager/examples/` hay dos herramientas de línea de comandos para desarrollo:

- `verify_ledger_stream` vuelve a calcular los hashes de páginas guardadas de la ruta nueva (ver
  [La lectura del ledger](#la-lectura-del-ledger)).
- `prune_copy` poda de una vez una **copia** de una base de datos, para medir y probar. No la uses
  nunca con una base de datos en uso.

## Volver al nodo oficial

Detén el nodo, cambia el programa y arráncalo con el mismo `db.location`.

Si usas `RADIX_NODE_KEYSTORE_PASSWORD_FILE`, pon en su lugar `RADIX_NODE_KEYSTORE_PASSWORD` antes de
arrancar el nodo oficial: no conoce el fichero y no podría abrir la clave. Con radixd, quita
`keystore_password_file` de `[java]`. El nodo oficial no hace caso de los demás ajustes nuevos.

- **Una base de datos que nunca se ha podado** se abre con los dos nodos. Ambos usan las mismas
  tablas y guardan el WAL en el mismo sitio, y el nodo oficial lee los ficheros comprimidos con zstd.
  Los ficheros nuevos los escribe a su manera.
- **Una base de datos podada** también se abre con el nodo oficial v1.4.0.0. El historial podado no
  vuelve: si se le pide, el nodo oficial responde con un error, `400`, o `500` para la versión 1. Si
  quieres poder volver al historial completo, antes de podar asegúrate de que puedes restaurar un
  snapshot completo. Probado el 25 de diciembre de 2026, con copias de bases podadas salvo en el
  validador:

  | Dónde | Qué se hizo | Resultado |
  |---|---|---|
  | Stokenet, nodo completo | El nodo oficial sincronizó desde la versión 42,15 millones hasta la punta, con una parada y un nuevo arranque por el camino; después este fork abrió la misma base | Las mismas raíces de estado, de transacciones y de recibos que otro nodo; el fork siguió |
  | Mainnet, nodo completo | Lo mismo, desde la versión 577,99 millones hasta la 580,00 millones, parado y arrancado en la punta | Lo mismo, con el nodo oficial antes y después de reiniciarlo, y con el fork |
  | Stokenet, validador | El nodo oficial validó 20 minutos con la propia base del validador y después el nodo volvió al fork | Ninguna propuesta fallada entre las últimas 100, mirado cada minuto |

  No se ha probado en un validador de mainnet.

La base de datos guarda dos datos que el nodo oficial no conoce, los dos en su tabla
`extensions_data`: las actualizaciones de protocolo recordadas y el punto al que ha llegado la poda.

Una versión antigua de este fork guardaba los WAL en `wal/`, donde el nodo oficial no los ve. Si el
nodo lo ejecuta radixd, no hay que hacer nada: antes de cada arranque los devuelve a donde todas las
versiones los leen, y si no puede, no arranca el nodo. Sin radixd, arranca una vez el fork actual sobre
una base así antes de volver; si no, se pierden las últimas escrituras, y en una copia de mainnet el
nodo oficial se paró con un error a los 3 segundos de arrancar.

## Ajustes

Todos son variables de entorno del nodo menos las dos últimas filas: una propiedad del nodo y una
variable que se lee al compilar. Un número que no se puede leer cuenta como no puesto.

### RocksDB

| Variable | Por defecto | Qué hace |
|---|---|---|
| `RADIXDLT_ROCKSDB_ALL_LEVEL_ZSTD` | activado | Comprime con zstd los ficheros nuevos. `0` deja la compresión por defecto de RocksDB |
| `RADIXDLT_ROCKSDB_BLOCK_CACHE_SIZE_MB` | `2048` | Memoria de la caché que comparten todas las tablas, en MiB |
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

### Ajustes de la poda

Solo cuentan si está puesta `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS`. Lee antes
[Poda del historial](#poda-del-historial).

| Variable | Por defecto | Qué hace |
|---|---|---|
| `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` | sin poner | **Activa la poda** y dice cuántas épocas de historial se conservan. Vale cualquier número, también `0`; el nodo nunca conserva menos de 8784 |
| `RADIXDLT_HISTORY_PRUNING_ALLOWED_FILE` | `history_pruning_allowed` en el directorio de la base de datos (`<db.location>/state_manager`) | El fichero de permiso |
| `RADIXDLT_HISTORY_PRUNING_BATCH_VERSIONS` | `10000` | Transacciones que se borran en cada lote |
| `RADIXDLT_HISTORY_PRUNING_BATCHES_PER_RUN` | `100` | Lotes de cada pasada, como máximo |
| `RADIXDLT_HISTORY_PRUNING_PAUSE_MS` | `20` | Pausa después de cada lote, en milisegundos |
| `RADIXDLT_HISTORY_PRUNING_INTERVAL_SECS` | `60` | Tiempo entre pasadas, en segundos |

### Otros ajustes

| Ajuste | Por defecto | Qué hace |
|---|---|---|
| `RADIX_NODE_KEYSTORE_PASSWORD_FILE` | sin poner | Fichero con la contraseña del almacén de claves; no cuenta un salto de línea al final. El nodo no arranca si el fichero falta o está vacío, ni si también está puesta `RADIX_NODE_KEYSTORE_PASSWORD` |
| `network.host_ip.verify_with_oracle` (propiedad del nodo) | `true` | Con `false` deja de preguntar a servicios externos si la IP pública configurada es la correcta |
| `RADIXD_LIB_VERSION` (al **compilar** la biblioteca de Rust) | sin poner | El texto que muestra `rn_native_library_info{version="…"}`. Sin él, la versión acaba en `-unlabelled` |

## Poda del historial

La poda borra transacciones antiguas para liberar disco. **Lo que borra no se puede recuperar de este
nodo.** Viene desactivada, y para activarla hacen falta dos pasos distintos. El espacio se libera según
RocksDB reescribe sus ficheros, no al momento.

### Activarla

1. Pon `RADIXDLT_HISTORY_PRUNING_KEEP_EPOCHS` y reinicia el nodo.
2. Escribe una versión de estado (*state version*) en el fichero de permiso. El nodo solo borra
   transacciones **por debajo** de esa versión. Sin el fichero no borra nada.

Con radixd, `radix-cli export verify --allow-pruning=FICHERO` escribe el fichero de permiso después de
comprobar con el nodo una copia exportada de ese historial; necesita también `--core-api` y `--network`. Sin radixd, escríbelo tú, y solo cuando estés seguro de que el
historial se conserva en otro sitio.

Pasada a pasada, el nodo borra hasta la menor de dos versiones: la del fichero y aquella en la que empiezan las épocas
que se conservan. Por ejemplo, con estos valores:

| | Versión de estado |
|---|---:|
| Principio de las épocas que se conservan | 5 000 000 |
| Fichero de permiso | 3 000 000 |
| **Primera versión que queda guardada** | **3 000 000** |

Si borras el fichero de permiso, la poda se detiene en la siguiente pasada. Lo borrado no vuelve.

### Por qué conserva al menos 8784 épocas

Una transacción puede ser válida durante un máximo de 8640 épocas, unos 30 días. Durante ese tiempo el nodo debe
recordar que ya se confirmó, o podría aceptarla dos veces. La poda conserva esas épocas y 144 más de
margen, alrededor de medio día, se configure el número que se configure.

### Qué se borra y qué queda

| Se borra por debajo del límite | Se conserva |
|---|---|
| Las transacciones, sus recibos y los datos de su ejecución local | Todo el estado actual: saldos, componentes, paquetes |
| Sus hashes, así que ya no se pueden buscar por hash | Las pruebas firmadas del ledger: la poda no las toca |
| Los datos de los acumuladores de transacciones y recibos | Los recibos de cambio de época que el nodo lee al arrancar |

Después de podar, el nodo:

- responde `410 Gone` cuando se le pide a la Core API una transacción borrada en
  `/core/stream/transactions`, `/core/stream/ledger-transactions`,
  `/core/lts/stream/transaction-outcomes` o `/core/lts/stream/account-transaction-outcomes`; el mensaje
  da la primera versión que conserva. Si se pide desde esa versión, `/core/stream/transactions` no
  incluye `previous_state_identifiers`, que se borró;
- no puede ayudar a otros nodos a sincronizar la parte borrada.

Cada lote se borra en una sola escritura atómica, que también anota el punto alcanzado. Si el nodo se
para a medias, sigue desde ahí.

### Seguirla

Después de cada pasada, el nodo escribe `history_pruning_status.json` junto al fichero de permiso.
`radix-cli storage status` lo muestra.

| Campo | Significado |
|---|---|
| `schema` | Formato del fichero: `1` |
| `keep_epochs` | Épocas que se conservan, aplicado ya el mínimo |
| `first_kept_version` | Primera versión que queda guardada |
| `floor` | Versión en la que empiezan las épocas que se conservan; `null` mientras el ledger sea más corto |
| `allowed` | Versión del fichero de permiso; `null` si no hay fichero o no se puede leer |
| `last_prune` | Transacciones, milisegundos y hora Unix de la última pasada que borró algo; `null` si ninguna lo ha hecho desde que arrancó el nodo |
| `updated_unix` | Hora Unix de la última pasada |

## La lectura del ledger

`POST /core/stream/ledger-transactions` devuelve transacciones en orden desde una versión de estado, y
las lee de tablas que tienen todos los nodos. La ruta oficial `/core/stream/transactions` necesita el
índice de ejecución local de transacciones; esta no.

```sh
curl -s http://127.0.0.1:3333/core/stream/ledger-transactions \
  -H 'Content-Type: application/json' \
  -d '{"network":"mainnet","from_state_version":1,"limit":100}'
```

- `limit` va de 1 a 1000. Una página acaba antes si pasa de 15 MiB.
- `next_state_version` dice dónde empieza la página siguiente. No aparece cuando la página ha llegado
  al final del ledger.
- Cada transacción lleva `raw_ledger_transaction_base64`, `ledger_receipt_sbor_base64` e
  `identifiers_sbor_base64`, en base64 estándar: los datos guardados con los que se pueden volver a
  calcular los hashes que firman los validadores.
- Quien calcule esos hashes y los compare con las pruebas firmadas de `/core/stream/proofs` no tiene que
  fiarse del nodo.

`verify_ledger_stream` hace la parte de los hashes:

```sh
cd core-rust
cargo run -p state-manager --example verify_ledger_stream -- page1.json page2.json
```

Las páginas deben ir en orden, ser de una sola época y empezar en la transacción que cerró la anterior.
La herramienta se detiene en el primer hash que no coincide, y muestra la primera y la última raíz.
**No** comprueba firmas: comparar esas raíces con las pruebas firmadas queda en tu mano.

| Código | Cuándo |
|---|---|
| `400` | Otra red, un `limit` fuera de rango o un `from_state_version` menor que 1 |
| `410` | Esa versión se podó |
| `500` | Las tablas guardadas no concuerdan entre sí |

La definición completa está en
[`core-api-schema.yaml`](../core-rust/core-api-server/core-api-schema.yaml).

## Mantener el fork

### Comprobar un cambio

Aquí Gradle necesita Java 17: si tu Java por defecto es más nuevo, pon en `JAVA_HOME` una instalación
de Java 17.

```sh
(cd core-rust && cargo test -p state-manager -p core-api-server)
./gradlew :core:test --tests '*KeysPasswordTest' --tests '*MemoryLeakDetectorTest'
```

| Prueba | Qué protege |
|---|---|
| `history_pruner_tests.rs` | El mínimo de épocas, los lotes atómicos, repetir un lote sin daño y que no se borre nada sin permiso |
| `wal_relocation_tests` (en `rocks_db.rs`) | Que con la disposición oficial se lean las últimas escrituras de este fork |
| `stream_ledger_transactions_tests.rs` | Los límites de página, la página siguiente, el historial podado y que un error de almacenamiento no se devuelva como una página corta |
| Las de `stream_transactions.rs` | Que un nodo podado responda desde la primera versión que conserva |
| Las de `protocol_state.rs` | Que lo recordado de una actualización de protocolo solo se use con la misma red y configuración |
| `KeysPasswordTest`, `MemoryLeakDetectorTest` | El fichero de la contraseña, y la zona de generación antigua de los recolectores G1 y serie |

### Pasar a una versión oficial nueva

1. Lleva los cambios a la etiqueta nueva: `git rebase --onto <etiqueta nueva> v1.4.0.0`.
2. Quita los cambios que la versión oficial ya incluya.
3. Mira la lista de tablas, `ALL_STATE_MANAGER_COLUMN_FAMILIES`. De cada tabla nueva, decide si es de las
   grandes y si la poda debe borrar en ella.
4. Comprueba que la validez máxima de una transacción (`max_epoch_range`) sigue siendo de 8640 épocas. Si
   ha crecido, `INTENT_REPLAY_EPOCHS` debe crecer igual.
5. Si ha cambiado la forma de evaluar las actualizaciones de protocolo, cambia `READINESS_CACHE_FORMAT`,
   para que no se use lo recordado antes.
6. Pasa las comprobaciones de arriba, arranca el nodo con una copia de una base de datos y comprueba
   páginas como en [La lectura del ledger](#la-lectura-del-ledger).
