# Borrar el historial antiguo

[English](prune-history.md) · [Qué cambia este fork](../radixd-fork.es.md) · [Índice de la documentación (en inglés)](../README.md)

Cómo hacer que el nodo borre transacciones antiguas, qué se pierde y cómo seguirlo. Las variables para
ajustarlo están en [Ajustes del fork](configuration.es.md#ajustes-de-la-poda).

La poda borra transacciones antiguas para liberar disco. **Lo que borra no se puede recuperar de este
nodo.** Viene desactivada, y para activarla hacen falta dos pasos distintos. El espacio se libera según
RocksDB reescribe sus ficheros, no al momento.

## Activarla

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

## Por qué conserva al menos 8784 épocas

Una transacción puede ser válida durante un máximo de 8640 épocas, unos 30 días. Durante ese tiempo el nodo debe
recordar que ya se confirmó, o podría aceptarla dos veces. La poda conserva esas épocas y 144 más de
margen, alrededor de medio día, se configure el número que se configure.

## Qué se borra y qué queda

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

## Seguirla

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
