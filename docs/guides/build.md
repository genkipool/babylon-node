# Download or build the fork

[Español](build.es.md) · [What this fork changes](../radixd-fork.md) · [Docs index](../README.md)

How to get this node on Linux, downloaded or built by you, and give it to radixd. The node has two parts,
and you need both: a Java program and a Rust library.

- To use the published release, [download it](#download-the-release) and then
  [put the two parts together](#put-the-two-parts-together). You do not have to build the node, only
  radixd, which has no release yet.
- To build the code yourself, start at [what you need to build](#what-you-need-to-build).

## Download the release

The [releases of the fork](https://github.com/genkipool/babylon-node/releases) are pre-releases: the fork is
experimental until its version 1.0.0. The library works on Ubuntu 22.04, Debian 12 and newer systems with
an x86_64 processor. These commands download the two parts to the folder `release-files` and check them:

```sh
VERSION=v1.4.0.0-radixd.0.3.0
URL=https://github.com/genkipool/babylon-node/releases/download/$VERSION
mkdir release-files && cd release-files
curl -fL --remote-name-all "$URL/babylon-node-$VERSION.zip" \
    "$URL/babylon-node-rust-arch-linux-x86_64-release-$VERSION.zip" "$URL/SHA256SUMS"
sha256sum --check --ignore-missing SHA256SUMS
cd ..
```

`sha256sum` must say `OK` for both `.zip` files. If it does not, delete the folder and download them again.

That check only finds a damaged download. To check also that GitHub built the files from the code of this
repository, use GitHub's program, [`gh`](https://cli.github.com), after `gh auth login`:

```sh
for f in release-files/*.zip; do gh attestation verify "$f" --repo genkipool/babylon-node; done
```

For each file, `gh` must say that an attestation matched. If it shows an error, do not use the files.

## What you need to build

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

With `SKIP_NATIVE_RUST_BUILD=TRUE`, Gradle does not build the library: `cargo build` does. The results
are:

| Part | File |
|---|---|
| Java program | `core/build/distributions/core-*.zip` |
| Rust library | `core-rust/target/release/libcorerust.so` |

To see your own version name in the metric `rn_native_library_info`, set
[`RADIXD_LIB_VERSION`](configuration.md#other-settings) when you run `cargo build`.

### The same files as a release

`docker/release/build.sh` builds the files of a release. It does not install or publish them. To
build, it needs an x86_64 machine with git and docker; it does not use the Java or the Rust of that
machine. The script builds the three parts one after the other. On a computer with 16 processors, the Java
program took one minute, and each library took less than 13 minutes. This example leaves the files in the
folder `release-files`:

```sh
docker/release/build.sh v1.4.0.0-radixd.0.3.0 release-files
```

| File | What it has |
|---|---|
| `babylon-node-VERSION.zip` | The Java program |
| `babylon-node-rust-arch-linux-x86_64-release-VERSION.zip` | The library, for x86_64 |
| `babylon-node-rust-arch-linux-aarch64-release-VERSION.zip` | The library, for ARM (aarch64) |

The script builds the commit you have checked out, without the changes that you have not committed. The
same commit with the same version always gives the same files, byte for byte. So you can check that the
files of a release come from this code. First go to the commit of the release, with its version in place of
`VERSION`:

```sh
git fetch origin --tags && git checkout --detach VERSION
```

Then run `docker/release/build.sh` with that same version. At the end of each part, the script
shows the `sha256sum` of its file. Each release has a file called `SHA256SUMS`: the line with the same file
name must show the same `sha256sum`.

The library works on Ubuntu 22.04, Debian 12 and newer systems. So far, the library for ARM has only been
loaded in an emulator, not on an ARM machine, and radixd does not support ARM yet.

To build only one part, write `java`, `x86_64` or `aarch64` at the end of the command.

## Put the two parts together

The machine that runs the node needs Java 17, even if you downloaded the files or built them with docker,
and the commands of this section need `unzip`. On Ubuntu 22.04 and Debian 12:

```sh
sudo apt install openjdk-17-jre-headless unzip
```

Both blocks of commands below put the two parts in one folder, `/opt/radix-node`. Use the first block if you
built the parts with the commands of [Build](#build), and the second one if you downloaded the release or
used `docker/release/build.sh`.

Do not choose a folder in your home: the user that runs the node must be able to read it. The folder must
not exist yet. If it does, the new build ends up in a folder inside it and `ls` lists the files of the old
one; to install another build, write another folder in `DIST`.

If you built the parts with the commands of [Build](#build):

```sh
DIST=/opt/radix-node
unzip -qo core/build/distributions/core-*.zip -d core/build/dist
cp core-rust/target/release/libcorerust.so core/build/dist/core-*/
sudo cp -r core/build/dist/core-* "$DIST"
sudo chmod -R a+rX "$DIST"
ls "$DIST/bin/core" "$DIST/libcorerust.so"
```

If the node will run on another machine, run the commands above on the machine where you built the two
parts. Then copy the folder `/opt/radix-node` to the same path on the machine that runs the node.

If you downloaded the release, or built the files with `docker/release/build.sh`, use these commands,
with your version in `VERSION`. Run them from the folder that contains `release-files`. If the node
will run on another machine, first copy the folder `release-files` to that machine and run the commands there:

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

In both cases, the last command must list both files.

## Give it to radixd

From the folder where you [built radixd](https://github.com/genkipool/radix-babylon-node-rust#build-and-check),
with the same `DIST`:

```sh
DIST=/opt/radix-node
sudo target/release/radixd init --network=stokenet --dist="$DIST"
```

`init` refuses a folder without `bin/core` or `libcorerust.so`. With `--version=VERSION`
instead of `--dist`, `init` does not use the folder in `DIST`: it downloads the official release, not one
of this fork.

### If radixd already runs a node here

Do not use `init`: it never replaces an installation. Write the folder of the new build in these two
places:

| File | What to change |
|---|---|
| `/etc/radixd/radixd.toml` | `dist_dir`: the folder with the Java program |
| The one that `environment_file` names in `radixd.toml`; `init` puts it in `/srv/radixd/environment` | `-Djava.library.path=`: the folder with the Rust library. If the file does not have this option, add it with its folder, such as `-Djava.library.path=/opt/radix-node`, inside the quotes of `JAVA_OPTS` |

Change both. With only one changed, the node starts without any warning, with the Java program of one
build and the library of the other.

If the machine has a second node, its settings are in `/etc/radixd/validator.toml` or
`/etc/radixd/full.toml`. Change `dist_dir` in that file too, and `-Djava.library.path=` in the file that
its `environment_file` names.

If the node ran an official release until now, look for `enabled = false` under `[index]`, in the same
file as `dist_dir`. `init --version` writes it, because an official release cannot fill radixd's index.
Change it to `enabled = true`: with the index off, radixd does not serve its API.
After the restart, the API answers with an error until the index is filled for the first time.

Then restart the node:

```sh
sudo radix-cli systemd restart
```

With two nodes, this command restarts the one that is running. The other one uses the new build the next
time you start it.

The folder of the old build stays where it was. To go back to that build, write its folder in the same
places. If you had to add the option `-Djava.library.path=`, do not write a folder in it: remove the
option, and the node uses its old library again. If the old build is an official release, also set `enabled
= false` under `[index]`, adding both lines if they are not there. Then restart the node again.

`radix-cli update apply` also replaces the fork, but with an official release. It writes the folder of
that release in the two files of one node only, and it does not change `enabled`. Set `enabled = false`
under `[index]` yourself, in the same file as `dist_dir`, adding both lines if they are not there, and
restart the node: with the index on, the API keeps answering, but with old data.
