# Volver al nodo oficial

[English](return-to-the-official-node.md) · [Qué cambia este fork](../radixd-fork.es.md) · [Índice de la documentación (en inglés)](../README.md)

Cómo cambiar este fork por el nodo oficial con la misma base de datos, y qué se ha probado.

## Qué hacer

Detén el nodo, cambia el programa y arráncalo con el mismo `db.location`.

Si usas `RADIX_NODE_KEYSTORE_PASSWORD_FILE`, pon en su lugar `RADIX_NODE_KEYSTORE_PASSWORD` antes de
arrancar el nodo oficial: no conoce el fichero y no podría abrir la clave. El nodo oficial no hace
caso de los demás ajustes nuevos.

Con radixd, quita `keystore_password_file` de `[java]` y pon `index.enabled = false`: el nodo oficial
no puede alimentar el índice de radixd, así que su API compatible con el Gateway deja de funcionar.

## Qué pasa con la base de datos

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

## Bases de datos de una versión antigua de este fork

Una versión antigua de este fork guardaba los WAL en `wal/`, donde el nodo oficial no los ve. Si el
nodo lo ejecuta radixd, no hay que hacer nada: antes de cada arranque los devuelve a donde todas las
versiones los leen, y si no puede, no arranca el nodo. Sin radixd, arranca una vez el fork actual sobre
una base así antes de volver; si no, se pierden las últimas escrituras, y en una copia de mainnet el
nodo oficial se paró con un error a los 3 segundos de arrancar.
