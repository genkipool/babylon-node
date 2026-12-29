# Qué cambia este fork

[English](radixd-fork.md) · [Índice de la documentación (en inglés)](README.md)

Esta rama es el nodo oficial de Radix Babylon, `v1.4.0.0`, con lo que
[radixd](https://github.com/genkipool/radix-babylon-node-rust) necesita del nodo que ejecuta. El
consenso, el motor y el protocolo entre nodos son los oficiales. El nodo también funciona sin radixd.
Esta página cuenta en qué se diferencia del nodo oficial, y las guías, cómo se usa el fork.

| Tu pregunta | Dónde |
|---|---|
| ¿En qué se diferencia del nodo oficial? | [Cambios](#cambios) |
| ¿Qué fallos del nodo oficial arregla? | [Fallos encontrados en el nodo oficial](official-node-faults.es.md) |
| ¿Cómo lo descargo o lo compilo? | [Descargar o compilar el fork](guides/build.es.md) |
| ¿Cómo compruebo que una versión publicada sale de este código? | [Los mismos ficheros que una versión publicada](guides/build.es.md#los-mismos-ficheros-que-una-versión-publicada) |
| ¿Puedo volver al nodo oficial? | [Volver al nodo oficial](guides/return-to-the-official-node.es.md) |
| ¿Qué ajustes nuevos hay? | [Ajustes del fork](guides/configuration.es.md) |
| ¿Cómo borro el historial antiguo y qué pierdo? | [Borrar el historial antiguo](guides/prune-history.es.md) |
| ¿Cómo leo el ledger con la ruta nueva? | [Leer el ledger de un nodo](guides/read-the-ledger.es.md) |
| ¿Cómo compruebo un cambio o paso a una versión oficial nueva? | [Mantener el fork](#mantener-el-fork) |

**Ramas.** Compila la rama predeterminada del repositorio, que es siempre la más nueva. Cada fase del
desarrollo de radixd tiene su propia rama (`radixd-f1`, `radixd-f2`, etc.), y cada rama contiene todas
las anteriores. Las anteriores se conservan porque hay páginas antiguas que las enlazan.

## Cambios

Las rutas de Rust empiezan en `core-rust/`; `state-manager` abrevia `state-manager/src` y `core-api`,
`core-api-server/src/core_api`. Las de Java empiezan en `core/src/main/java/com/radixdlt/`.

En esta página, *el directorio de la base de datos* es la carpeta `state_manager` que hay dentro de
`db.location`, la propiedad del nodo.

| Cambio | Para qué | Activo de serie | Dónde |
|---|---|---|---|
| Ajustes de RocksDB: compresión zstd, bloques y ficheros más grandes, una caché compartida y otra pequeña para los recibos, un tope al registro de escritura (WAL) y 10 logs informativos de RocksDB como máximo | Una base de datos más pequeña, menos ficheros abiertos y una caché de tamaño conocido | Sí | `state-manager/store/rocks_db.rs` |
| Los WAL que una versión antigua de este fork dejó en `wal/` vuelven al directorio de la base de datos | El nodo oficial solo aplica los que encuentra ahí | Sí; no hace nada si no hay `wal/` | `state-manager/store/rocks_db.rs` |
| Ruta `/core/stream/ledger-transactions` en la Core API | Cada transacción con su recibo, que las pruebas firmadas del ledger cubren, en nodos sin el índice de ejecución local | Sí | `core-api/handlers/stream_ledger_transactions.rs` |
| `410 Gone` para el historial que el nodo ha podado | Antes se respondía `500`, o un `400` que no hablaba de la poda | Sí | `core-api/errors.rs` |
| Si otro nodo pide sincronizar historial podado, se le rechaza al momento | El nodo leía un lote de pruebas antes de ver que no tenía nada que servir | Sí | `state-manager/store/rocks_db.rs` |
| Se leen las filas del índice de ejecución local que escribió la v1.2.0.x | `/core/stream/transactions` respondía `500` para algunas transacciones antiguas, como las actualizaciones de protocolo que un nodo registró mientras usaba la v1.2.0.x ([fallo N2](official-node-faults.es.md#n2-corestreamtransactions-responde-500-para-algunas-actualizaciones-de-protocolo-antiguas)) | Sí | `state-manager/store/local_execution_codec.rs` |
| Se pueden borrar las transacciones antiguas y conservar las últimas épocas ([Borrar el historial antiguo](guides/prune-history.es.md)) | La base de datos ocupa menos disco | **No** | `state-manager/store/history_pruner.rs` |
| Las actualizaciones de protocolo ya validadas se recuerdan, y el resto se evalúan en paralelo | Un arranque más rápido con el mismo resultado | Sí | `state-manager/protocol/protocol_state.rs` |
| La comprobación externa de la IP pública configurada se hace en segundo plano | El arranque esperaba a servicios externos | Sí | `p2p/hostip/StandardHostIp.java` |
| La contraseña del almacén de claves puede venir de un fichero | No hace falta que la contraseña esté en el entorno del proceso | **No** | `keys/Keys.java` |
| El detector de fugas de memoria ya no falla con recolectores de basura distintos de G1 | Fallaba en cada recolección ([fallo N1](official-node-faults.es.md#n1-el-detector-de-fugas-de-memoria-falla-si-java-no-usa-el-recolector-de-basura-g1)) | Sí | `utils/MemoryLeakDetector.java` |
| La métrica `rn_native_library_info` y los tiempos de arranque en el log | Saber qué compilación se ejecuta y en qué se va el arranque | Sí | `state-manager/metrics.rs`, `state-manager/state_manager.rs` |

En `core-rust/state-manager/examples/` hay dos herramientas de línea de comandos para desarrollo:

- `verify_ledger_stream` vuelve a calcular los hashes de páginas guardadas de la ruta nueva (ver
  [Leer el ledger de un nodo](guides/read-the-ledger.es.md)).
- `prune_copy` poda de una vez una **copia** de una base de datos, para medir y probar. No la uses
  nunca con una base de datos en uso.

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
| `history_pruner_tests.rs` | El mínimo de épocas que se conservan, los lotes atómicos, repetir un lote sin daño y que no se borre nada sin permiso |
| `wal_relocation_tests` (en `rocks_db.rs`) | Que con la disposición oficial se lean las últimas escrituras de este fork |
| `receipts_cache_tests` (en `rocks_db.rs`) | Que solo la tabla de recibos limita la memoria de sus índices; las tablas que lee la ejecución tienen los suyos siempre cargados |
| `stream_ledger_transactions_tests.rs` | Los límites de página, la página siguiente, el historial podado y que un error de almacenamiento no se devuelva como una página corta |
| `local_execution_codec_tests.rs` | Que se leen tres filas que escribió un nodo de mainnet con la v1.2.0.x, que no se pierde ningún campo en ninguno de los dos formatos antiguos y que una fila dañada se sigue rechazando |
| Las de `stream_transactions.rs` | Que un nodo podado responda desde la primera versión que conserva |
| Las de `protocol_state.rs` | Que lo recordado de una actualización de protocolo solo se use con la misma red y configuración |
| `KeysPasswordTest`, `MemoryLeakDetectorTest` | El fichero de la contraseña, y la generación vieja de los recolectores G1 y serie |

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
   páginas de la ruta nueva como en [Leer el ledger de un nodo](guides/read-the-ledger.es.md).
