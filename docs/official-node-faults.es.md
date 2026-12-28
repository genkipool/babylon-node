# Fallos encontrados en el nodo oficial

[English](official-node-faults.md) · [Qué cambia este fork](radixd-fork.es.md) · [Índice de la documentación (en inglés)](README.md)

Esta página reúne los fallos que hemos encontrado en el nodo oficial de Radix Babylon, `v1.4.0.0`, al
desarrollar y usar este fork: qué se ve, por qué pasa, cómo lo arregla este fork y qué puedes hacer si
usas el nodo oficial.

Un fallo solo entra en la lista si lo hemos visto ocurrir y hemos encontrado su causa en el código
oficial. Lo que hemos comprobado y no es un fallo está [al final](#comprobado-y-no-es-un-fallo).

| Fallo | Qué se ve | A quién afecta | En este fork |
|---|---|---|---|
| [N1](#n1-el-detector-de-fugas-de-memoria-falla-si-java-no-usa-el-recolector-de-basura-g1) | Un `NullPointerException` de `MemoryLeakDetector` en la salida de error del nodo en cada recolección de basura | Nodos cuyo Java no usa el recolector de basura G1, como los que tienen una sola CPU | Arreglado en `fcb7786e5b` |
| [N2](#n2-corestreamtransactions-responde-500-para-algunas-actualizaciones-de-protocolo-antiguas) | `/core/stream/transactions` responde `500` para ciertas transacciones antiguas, sobre todo actualizaciones de protocolo | Nodos con el índice de ejecución local que registraron una actualización de protocolo mientras usaban la v1.2.0.x o, según el código, cualquier transacción mientras usaban la v1.2.0.1 o la v1.2.0.2 | Arreglado en `984477743e` y `87b677d979` |

Los fallos del Gateway oficial están en el
[repositorio de radixd](https://github.com/genkipool/radix-babylon-node-rust/blob/main/docs/OFFICIAL-ISSUES.es.md).

## N1: el detector de fugas de memoria falla si Java no usa el recolector de basura G1

**Qué se ve.** En cada recolección de basura, Java escribe un `NullPointerException` con su traza,
lanzado por `MemoryLeakDetector`. Sale por la salida de error del nodo, la que enseñan `docker logs` o
`journalctl`, y no en `logs/radixdlt-core.log`. Lo vimos cada minuto en un validador de Stokenet con una
CPU. El nodo sigue funcionando, pero el detector nunca avisa de una fuga de memoria.

**Causa.** El detector mira cuánto ocupa la generación vieja, la parte de la memoria de Java donde se
guardan los objetos que duran mucho. Solo la busca por el nombre que le da el recolector G1, `G1 Old
Gen`. En una máquina con una CPU o poca memoria, Java elige el recolector serie, que la llama `Tenured
Gen`. El detector no encuentra nada con el nombre que busca y falla al intentar leer cuánto ocupa esa
parte. El código está en `core/src/main/java/com/radixdlt/utils/MemoryLeakDetector.java`.

**Arreglo en este fork.** El detector conoce los nombres que usan los recolectores G1, serie y paralelo
(`G1 Old Gen`, `Tenured Gen`, `PS Old Gen`) y el del ZGC generacional, que existe desde Java 21 (`ZGC
Old Generation`). Con cualquier otro recolector, incluido el ZGC de Java 17, no hace nada. Hemos
ejecutado el detector por separado con Java 17 y los recolectores serie, paralelo, G1 y ZGC: el oficial
lanza la excepción con todos menos G1; el de este fork, con ninguno.

**Con el nodo oficial.** Si añades `-XX:+UseG1GC` a las opciones de Java del nodo, Java usa G1, el
recolector cuyo nombre conoce el detector. Con G1 la excepción no aparece: lo hemos comprobado con el
detector por separado, con Java 17 y una CPU, no con un nodo entero.

## N2: `/core/stream/transactions` responde `500` para algunas actualizaciones de protocolo antiguas

**Qué se ve.** En un nodo de mainnet cuya base de datos tiene registros escritos por la v1.2.0.x, al
llamar a `/core/stream/transactions` con `from_state_version` 45746678, 92004927 o 92004930, y `limit`
1, la respuesta era esta con cualquier formato que se pidiera:

```
500 {"error_type":"Basic","code":500,"message":"Unexpected server error"}
```

Esas tres transacciones son actualizaciones de protocolo. También falla cualquier página que incluya una
de ellas, empiece en la versión que empiece. Según el código, `/core/lts/stream/transaction-outcomes`
falla igual, porque lee las mismas filas; no hemos probado esa ruta.

**Causa.** El nodo guarda un registro de lo que hizo cada transacción: el índice de ejecución local.
Está activado salvo que `db.local_transaction_execution_index.enable` sea `false`. Una actualización de
protocolo puede cambiar los ajustes con los que arranca el Radix Engine. La v1.2.0.x anotaba ese cambio
como `BootLoader(tipo)`; desde la v1.2.1, cada tipo de ajuste tiene un nombre propio. El formato del
registro cambió sin que cambiara su número de versión, así que un nodo posterior lee un registro antiguo
como si fuera nuevo, no puede descodificarlo, falla y responde `500`.

Vimos este fallo en un nodo que usaba este fork antes del arreglo. El formato del índice de ejecución
local es el del nodo oficial; este fork no lo había cambiado.

Según el código, la v1.2.0.1 y la v1.2.0.2 escribían también un parámetro de costes más,
`abort_when_loan_repaid`, en el registro de cada transacción. Por eso `/core/stream/transactions` falla
para todas las transacciones que un nodo registró mientras usaba la v1.2.0.1 o la v1.2.0.2, no solo para
las actualizaciones de protocolo. No hemos visto ninguna base de datos con registros así. Esas dos
versiones tienen etiqueta en el repositorio oficial, pero no están publicadas en GitHub Releases.

**Arreglo en este fork.** Cuando un registro no se puede descodificar con el formato actual, el nodo lo
lee con los de la v1.2.0.x: el de la v1.2.0.3 y la v1.2.0.4, y el de la v1.2.0.1 y la v1.2.0.2. La base
de datos no se reescribe. El código está en
`core-rust/state-manager/src/store/local_execution_codec.rs`. Sus pruebas usan los registros de esas
tres transacciones, y el nodo de mainnet ya responde `200` para las tres. Para la v1.2.0.1 y la v1.2.0.2,
las pruebas usan esos mismos registros con el parámetro de más añadido.

**Con el nodo oficial.** Para leer el ledger sin una de esas transacciones, haz dos peticiones. Por
ejemplo, para saltarte la 45746678, la primera pide una página que acabe en la 45746677 y la segunda,
una que empiece en la 45746679. Según el código, las dos peticiones funcionan; no las hemos probado. La
transacción que te saltas no se puede leer así.

Según el código, un nodo que registra esas actualizaciones de protocolo mientras usa la v1.2.1 o una
posterior no tiene el fallo. Por tanto, el fallo se evita sincronizando desde el principio una base de
datos nueva con una versión actual; no hemos hecho esa sincronización para comprobarlo.

## Comprobado y no es un fallo

- **El nodo tiene abiertos decenas de miles de ficheros.** Un nodo de mainnet tenía 42&nbsp;058 ficheros
  abiertos, con un límite de 65&nbsp;536; 36&nbsp;448 de ellos guardaban recibos de transacciones. El
  nodo oficial escribe muchos ficheros pequeños, así que el número crece con el ledger. Un proceso que
  llega al límite no puede abrir más ficheros, así que súbelo a tiempo: `LimitNOFILE` en un servicio de
  systemd, `ulimits.nofile` en Docker Compose. Este fork mantiene abiertos como mucho 20&nbsp;000
  ficheros de la base de datos y los escribe más grandes: en ese mismo nodo, después de reescribir la
  base de datos entera, los ficheros abiertos bajaron a 1786. En [Ajustes del
  fork](guides/configuration.es.md) se explica cómo reescribirla.
- **`/core/stream/transactions` se niega a responder si el índice de ejecución local está desactivado.**
  Es intencionado: la respuesta es un `400` que dice que hace falta el índice y que activarlo obliga a
  borrar el ledger y sincronizar de nuevo. La ruta `/core/stream/ledger-transactions` de este fork [no
  necesita ese índice](guides/read-the-ledger.es.md).
