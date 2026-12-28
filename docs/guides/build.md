# Build the fork

[Español](build.es.md) · [What this fork changes](../radixd-fork.md) · [Docs index](../README.md)

How to build this node on Linux and give the result to radixd. No release of the fork is published yet.
The node has two parts, and you need both: a Java program and a Rust library.

## What you need

- **Java 17 (JDK).** Gradle fails here with newer versions, such as 26. If your default Java is
  another one, set `JAVA_HOME` to a Java 17 installation.
- **Rust, installed with [rustup](https://rustup.rs).** The right version is chosen by
  `core-rust/rust-toolchain.toml`, and rustup downloads it.
- **A C++ compiler, libclang, OpenSSL and pkg-config,** for the Rust library. On Debian 12, the
  `Dockerfile` installs `build-essential`, `libclang-dev`, `libssl-dev` and `pkg-config`.
- `git` and `unzip`.

The library needs a glibc at least as new as the one of the machine that built it: build on the machine
that will run the node, or on an older system.

## Build

```sh
git clone https://github.com/genkipool/babylon-node && cd babylon-node
SKIP_NATIVE_RUST_BUILD=TRUE ./gradlew clean build -x test
(cd core-rust && cargo build --release)
```

If you already have a copy of the repository, `git pull` keeps you on the branch you had. Go to the
newest one with these commands, and then run the last two of the block above:

```sh
git fetch origin
git remote set-head origin --auto
git checkout --detach origin/HEAD
```

With `SKIP_NATIVE_RUST_BUILD=TRUE`, Gradle does not build the library: the next command does. The results
are:

| Part | File |
|---|---|
| Java program | `core/build/distributions/core-*.zip` |
| Rust library | `core-rust/target/release/libcorerust.so` |

To see your own version name in the metric `rn_native_library_info`, set
[`RADIXD_LIB_VERSION`](configuration.md#other-settings) when you run `cargo build`.

## Put the two parts together

These commands put both parts in one folder, `/opt/radix-node`. Do not choose a folder in your home: the
user that runs the node must be able to read it. The folder must not exist yet. If it does, the new build
ends up in a folder inside it and `ls` lists the files of the old one; to install another build, write
another folder in `DIST`.

```sh
DIST=/opt/radix-node
unzip -q core/build/distributions/core-*.zip -d core/build/dist
cp core-rust/target/release/libcorerust.so core/build/dist/core-*/
sudo cp -r core/build/dist/core-* "$DIST"
ls "$DIST/bin/core" "$DIST/libcorerust.so"
```

The last command must list both files.

## Give it to radixd

From the folder where you [built radixd](https://github.com/genkipool/radix-babylon-node-rust#build-and-check),
with the same `DIST`:

```sh
DIST=/opt/radix-node
sudo target/release/radixd init --network=stokenet --dist="$DIST"
```

`init` refuses a folder without `bin/core` or `libcorerust.so`. `init --version=VERSION` does not use
your build: it downloads the official release. In the same way, `radix-cli update apply` installs
official releases, which replace the fork until you build it again.
