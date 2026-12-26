# Leer el ledger de un nodo

[English](read-the-ledger.md) · [Qué cambia este fork](../radixd-fork.es.md) · [Índice de la documentación (en inglés)](../README.md)

Cómo leer cada transacción con su recibo desde la ruta que añade este fork, y comprobar los hashes.

## La ruta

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

## Comprobar los hashes

`verify_ledger_stream` hace la parte de los hashes:

```sh
cd core-rust
cargo run -p state-manager --example verify_ledger_stream -- page1.json page2.json
```

Las páginas deben ir en orden, ser de una sola época y empezar en la transacción que cerró la anterior.
La herramienta se detiene en el primer hash que no coincide, y muestra la primera y la última raíz.
**No** comprueba firmas: comparar esas raíces con las pruebas firmadas queda en tu mano.

## Errores

| Código | Cuándo |
|---|---|
| `400` | Otra red, un `limit` fuera de rango o un `from_state_version` menor que 1 |
| `410` | Esa versión se podó |
| `500` | Las tablas guardadas no concuerdan entre sí |

La definición completa está en
[`core-api-schema.yaml`](../../core-rust/core-api-server/core-api-schema.yaml).
