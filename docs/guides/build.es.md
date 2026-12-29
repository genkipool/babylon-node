# Descargar o compilar el fork

[English](build.md) · [Qué cambia este fork](../radixd-fork.es.md) · [Índice de la documentación (en inglés)](../README.md)

Cómo conseguir este nodo en Linux, descargado o compilado por ti, y dárselo a radixd. El nodo tiene dos
partes y hacen falta las dos: un programa de Java y una biblioteca de Rust.

- Para usar la versión publicada, [descárgala](#descargar-la-versión-publicada) y después
  [junta las dos partes](#juntar-las-dos-partes). No tienes que compilar el nodo, solo radixd, que aún no
  tiene ninguna versión publicada.
- Para compilar el código tú, empieza en [qué necesitas para compilar](#qué-necesitas-para-compilar).

## Descargar la versión publicada

Las [versiones publicadas del fork](https://github.com/genkipool/babylon-node/releases) son preliminares: el
fork es experimental hasta su versión 1.0.0. La biblioteca funciona en Ubuntu 22.04, en Debian 12 y en
sistemas más nuevos con procesador x86_64. Estas órdenes descargan las dos partes en la carpeta
`release-files` y las comprueban:

```sh
VERSION=v1.4.0.0-radixd.0.3.0
URL=https://github.com/genkipool/babylon-node/releases/download/$VERSION
mkdir release-files && cd release-files
curl -fL --remote-name-all "$URL/babylon-node-$VERSION.zip" \
    "$URL/babylon-node-rust-arch-linux-x86_64-release-$VERSION.zip" "$URL/SHA256SUMS"
sha256sum --check --ignore-missing SHA256SUMS
cd ..
```

`sha256sum` debe decir `La suma coincide` (u `OK`, si el sistema está en inglés) en los dos ficheros `.zip`.
Si no lo dice, borra la carpeta y descárgalos otra vez.

Esa comprobación solo detecta una descarga dañada. Para comprobar también que GitHub compiló los ficheros
con el código de este repositorio, usa el programa de GitHub, [`gh`](https://cli.github.com), después de
`gh auth login`:

```sh
for f in release-files/*.zip; do gh attestation verify "$f" --repo genkipool/babylon-node; done
```

Para cada fichero, `gh` debe decir que una atestación coincide (`attestation matched`). Si muestra un error,
no uses los ficheros.

## Qué necesitas para compilar

- **Java 17 (JDK).** Aquí Gradle falla con versiones más nuevas, como la 26. Si tu Java por defecto es
  otro, pon en `JAVA_HOME` una instalación de Java 17.
- **Rust, instalado con [rustup](https://rustup.rs).** La versión la elige
  `core-rust/rust-toolchain.toml`, y rustup la descarga.
- **Un compilador de C++, libclang, OpenSSL y pkg-config,** para la biblioteca de Rust. En Debian 12, el
  `Dockerfile` instala `build-essential`, `libclang-dev`, `libssl-dev` y `pkg-config`.
- `git` y `unzip`.

La biblioteca necesita una glibc al menos tan nueva como la de la máquina que la compiló: compila en la
máquina que va a ejecutar el nodo, o en un sistema más antiguo.

## Compilar

```sh
git clone https://github.com/genkipool/babylon-node && cd babylon-node
SKIP_NATIVE_RUST_BUILD=TRUE ./gradlew clean build -x test
(cd core-rust && cargo build --release)
```

Si ya tienes una copia del repositorio, `git pull` te deja en la rama que tenías. Pasa a la más nueva
con estas órdenes y ejecuta después las dos últimas del bloque de arriba:

```sh
git fetch origin
git remote set-head origin --auto
git checkout --detach origin/HEAD
```

Con `SKIP_NATIVE_RUST_BUILD=TRUE`, Gradle no compila la biblioteca: lo hace `cargo build`. Los
resultados son:

| Parte | Fichero |
|---|---|
| Programa de Java | `core/build/distributions/core-*.zip` |
| Biblioteca de Rust | `core-rust/target/release/libcorerust.so` |

Para ver un nombre de versión tuyo en la métrica `rn_native_library_info`, pon
[`RADIXD_LIB_VERSION`](configuration.es.md#otros-ajustes) al ejecutar `cargo build`.

### Los mismos ficheros que una versión publicada

`docker/release/build.sh` compila los ficheros de una versión. No los instala ni los publica. Para
compilar necesita una máquina x86_64 con git y docker; no usa el Java ni el Rust de esa máquina. El guion
compila las tres partes una detrás de otra. En un ordenador con 16 procesadores, el programa de Java tardó
un minuto, y cada biblioteca, menos de 13 minutos. Este ejemplo deja los ficheros en la carpeta
`release-files`:

```sh
docker/release/build.sh v1.4.0.0-radixd.0.3.0 release-files
```

| Fichero | Qué lleva |
|---|---|
| `babylon-node-VERSIÓN.zip` | El programa de Java |
| `babylon-node-rust-arch-linux-x86_64-release-VERSIÓN.zip` | La biblioteca, para x86_64 |
| `babylon-node-rust-arch-linux-aarch64-release-VERSIÓN.zip` | La biblioteca, para ARM (aarch64) |

El guion compila el *commit* en el que estás, sin los cambios que no hayas confirmado con `git commit`. El
mismo *commit* con la misma versión da siempre los mismos ficheros, byte a byte. Así puedes comprobar que
los ficheros de una versión publicada salen de este código. Ponte antes en el *commit* de esa versión,
escribiéndola en lugar de `VERSIÓN`:

```sh
git fetch origin --tags && git checkout --detach VERSIÓN
```

Después ejecuta `docker/release/build.sh` con esa misma versión. Al acabar cada parte, el guion
muestra el `sha256sum` de su fichero. Cada versión publicada lleva un fichero llamado `SHA256SUMS`: la
línea con el mismo nombre de fichero debe mostrar el mismo `sha256sum`.

La biblioteca funciona en Ubuntu 22.04, en Debian 12 y en sistemas más nuevos. Hasta ahora, la biblioteca
para ARM solo se ha cargado en un emulador, no en una máquina ARM, y radixd todavía no es compatible con ARM.

Para compilar una sola parte, escribe `java`, `x86_64` o `aarch64` al final de la orden.

## Juntar las dos partes

La máquina que ejecuta el nodo necesita Java 17, aunque hayas descargado los ficheros o los hayas compilado
con docker, y las órdenes de esta sección necesitan `unzip`. En Ubuntu 22.04 y Debian 12:

```sh
sudo apt install openjdk-17-jre-headless unzip
```

Los dos bloques de órdenes de abajo juntan las dos partes en una carpeta, `/opt/radix-node`. Usa el primero
si compilaste las partes con las órdenes de [Compilar](#compilar), y el segundo si descargaste la versión
publicada o usaste `docker/release/build.sh`.

No elijas una carpeta que esté dentro de tu carpeta personal: el usuario que ejecuta el nodo debe poder
leerla. La carpeta no debe existir todavía. Si existe, la compilación nueva acaba en una carpeta dentro de
ella y `ls` muestra los ficheros de la anterior; para instalar otra compilación, pon otra carpeta en `DIST`.

Si compilaste las partes con las órdenes de [Compilar](#compilar):

```sh
DIST=/opt/radix-node
unzip -qo core/build/distributions/core-*.zip -d core/build/dist
cp core-rust/target/release/libcorerust.so core/build/dist/core-*/
sudo cp -r core/build/dist/core-* "$DIST"
sudo chmod -R a+rX "$DIST"
ls "$DIST/bin/core" "$DIST/libcorerust.so"
```

Si el nodo va a funcionar en otra máquina, ejecuta las órdenes de arriba en la máquina donde compilaste las
dos partes. Copia después la carpeta `/opt/radix-node` a la misma ruta en la máquina que ejecuta el nodo.

Si descargaste la versión publicada, o compilaste los ficheros con `docker/release/build.sh`, usa estas
órdenes, con tu versión en `VERSION`. Ejecútalas desde la carpeta que contiene
`release-files`. Si el nodo va a funcionar en otra máquina, copia antes la carpeta `release-files` a esa
máquina y ejecuta allí las órdenes:

```sh
DIST=/opt/radix-node
VERSION=v1.4.0.0-radixd.0.3.0
unzip -qo "release-files/babylon-node-$VERSION.zip" -d release-files
unzip -qo "release-files/babylon-node-rust-arch-linux-$(uname -m)-release-$VERSION.zip" \
    -d "release-files/core-$VERSION"
sudo cp -r "release-files/core-$VERSION" "$DIST"
sudo chmod -R a+rX "$DIST"
ls "$DIST/bin/core" "$DIST/libcorerust.so"
```

En los dos casos, la última orden debe mostrar los dos ficheros.

## Dárselo a radixd

Desde la carpeta donde [compilaste radixd](https://github.com/genkipool/radix-babylon-node-rust/blob/main/README.es.md#compilación-y-comprobaciones),
con el mismo `DIST`:

```sh
DIST=/opt/radix-node
sudo target/release/radixd init --network=stokenet --dist="$DIST"
```

`init` rechaza una carpeta a la que le falte `bin/core` o `libcorerust.so`. Con
`--version=VERSIÓN` en lugar de `--dist`, `init` no usa la carpeta de `DIST`: descarga la versión oficial,
no una de este fork.

### Si radixd ya ejecuta un nodo en esta máquina

No uses `init`: nunca sustituye una instalación. Escribe la carpeta de la compilación nueva en estos dos
sitios:

| Fichero | Qué cambiar |
|---|---|
| `/etc/radixd/radixd.toml` | `dist_dir`: la carpeta con el programa de Java |
| El que indica `environment_file` en `radixd.toml`; `init` lo pone en `/srv/radixd/environment` | `-Djava.library.path=`: la carpeta con la biblioteca de Rust. Si el fichero no tiene esta opción, añádela con su carpeta, por ejemplo `-Djava.library.path=/opt/radix-node`, dentro de las comillas de `JAVA_OPTS` |

Cambia los dos. Si cambias solo uno, el nodo arranca sin ningún aviso, con el programa de Java de una
compilación y la biblioteca de la otra.

Si la máquina tiene un segundo nodo, sus ajustes están en `/etc/radixd/validator.toml` o en
`/etc/radixd/full.toml`. Cambia también `dist_dir` en ese fichero, y `-Djava.library.path=` en el
fichero que indica su `environment_file`.

Si el nodo usaba hasta ahora una versión oficial, busca `enabled = false` en `[index]`, en el mismo
fichero que `dist_dir`. Lo escribe `init --version`, porque una versión oficial no puede llenar el
índice de radixd. Cámbialo a `enabled = true`: con el índice desactivado, radixd no ofrece su API.
Después de reiniciar, la API responde con un error hasta que el índice se llena por primera vez.

Después, reinicia el nodo:

```sh
sudo radix-cli systemd restart
```

Con dos nodos, esta orden reinicia el que está funcionando. El otro usará la compilación nueva la próxima
vez que lo arranques.

La carpeta de la compilación anterior se queda donde estaba. Para volver a esa compilación, escribe su
carpeta en los mismos sitios. Si tuviste que añadir la opción `-Djava.library.path=`, no escribas una
carpeta en ella: quita la opción, y el nodo vuelve a usar su biblioteca anterior. Si la compilación
anterior es una versión oficial, pon también `enabled = false` en `[index]`, añadiendo las dos líneas si no
están. Después, reinicia otra vez el nodo.

`radix-cli update apply` también sustituye el fork, pero por una versión oficial. Escribe la carpeta de
esa versión en los dos ficheros de un solo nodo, y no cambia `enabled`. Pon tú `enabled = false` en
`[index]`, en el mismo fichero que `dist_dir`, añadiendo las dos líneas si no están, y reinicia el nodo:
con el índice activado, la API sigue respondiendo, pero con datos antiguos.
