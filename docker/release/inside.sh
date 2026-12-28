#!/usr/bin/env bash
# The part of build.sh that runs inside the container. Everything that can change the result is
# fixed here: the packages by the date of the archive, Gradle and rustup by their checksums, the Java
# libraries by theirs, in verification-metadata.xml, the Rust ones by Cargo.lock, Rust by its version
# in core-rust/rust-toolchain.toml (rustup checks it against the server of Rust), and the folders,
# because their names end up in the library.
#
# After changing a Java library or a Gradle plugin, write verification-metadata.xml again: with Java 17,
# in a clean copy of the repository with that file copied into its folder gradle/,
#   SKIP_NATIVE_RUST_BUILD=TRUE GRADLE_USER_HOME=$(mktemp -d) \
#       ./gradlew --write-verification-metadata sha256 :core:distZip -x test
# and copy it back here. It adds checksums and does not take away the ones that are no longer used.
set -euo pipefail
umask 022
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8 TZ=UTC HOME=/root

packages_date=20261227T000000Z
rustup=1.29.0
rustup_sha256=4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10

die() {
    echo "$PART: $*" >&2
    exit 1
}

packages() {
    echo "deb https://snapshot.ubuntu.com/ubuntu/$packages_date jammy main universe
deb https://snapshot.ubuntu.com/ubuntu/$packages_date jammy-updates main universe
deb https://snapshot.ubuntu.com/ubuntu/$packages_date jammy-security main universe" >/etc/apt/sources.list
    # The image has no certificates to check the server with, so they are the first thing to install.
    # What is installed is checked all the same: apt accepts only what Ubuntu has signed. But who
    # answers in place of the server can leave a list out, so they are asked for again with the
    # certificates. Without Error-Mode, a list that is missing is only a warning.
    local options=(-o Acquire::Retries=5 -o APT::Update::Error-Mode=any)
    local unchecked=("${options[@]}" -o Acquire::https::Verify-Peer=false)
    apt-get "${unchecked[@]}" update -qq
    apt-get "${unchecked[@]}" install -y -qq --no-install-recommends ca-certificates >/dev/null
    apt-get "${options[@]}" update -qq
    apt-get "${options[@]}" install -y -qq --no-install-recommends "$@" >/dev/null
}

java_program() {
    packages openjdk-17-jdk-headless
    cd /work
    export JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64 SKIP_NATIVE_RUST_BUILD=TRUE
    "$JAVA_HOME/bin/java" -version
    cp docker/release/verification-metadata.xml gradle/
    export VERSION_BRANCH="" VERSION_COMMIT="$COMMIT" VERSION_BUILD="${COMMIT:0:8}"
    export VERSION_DISPLAY="$VERSION" VERSION_TAG="$VERSION" VERSION_LAST_TAG="$VERSION"
    ./gradlew --no-daemon --no-build-cache -q :core:distZip -x test
    local zip=core/build/distributions/core-$VERSION.zip name
    "$JAVA_HOME/bin/jar" tf "$zip" >/tmp/names
    for name in bin/core "lib/core-$VERSION.jar"; do
        grep -Fxq "core-$VERSION/$name" /tmp/names || die "the zip has no $name"
    done
    finish "$zip"
}

library() {
    local target=$PART-unknown-linux-gnu gcc=$PART-linux-gnu-gcc
    local needed=(build-essential curl pkg-config clang libclang-dev binutils zip)
    if [ "$PART" = aarch64 ]; then
        needed+=(gcc-aarch64-linux-gnu g++-aarch64-linux-gnu libc6-dev-arm64-cross qemu-user)
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=$gcc
    fi
    packages "${needed[@]}"

    curl --proto =https --tlsv1.2 -sSf --retry 5 -o /tmp/rustup-init \
        "https://static.rust-lang.org/rustup/archive/$rustup/x86_64-unknown-linux-gnu/rustup-init"
    echo "$rustup_sha256  /tmp/rustup-init" | sha256sum --check --quiet
    chmod +x /tmp/rustup-init
    RUSTUP_TOOLCHAIN=$(sed -n 's/^channel = "\(.*\)"/\1/p' /work/core-rust/rust-toolchain.toml)
    export RUSTUP_TOOLCHAIN
    /tmp/rustup-init -y -q --no-modify-path --profile minimal \
        --default-toolchain "$RUSTUP_TOOLCHAIN" --target "$target" >/dev/null
    /root/.cargo/bin/rustc --version
    "$gcc" --version | sed -n 1p

    cd /work/core-rust
    RADIXD_LIB_VERSION=$VERSION /root/.cargo/bin/cargo build --release --locked --target "$target"
    local so=target/$target/release/libcorerust.so
    check "$so" "$gcc"
    # Zip keeps the date of the file: always the same one.
    touch -d 1980-01-01T00:00:00Z "$so"
    zip -X -j -q /tmp/library.zip "$so"
    finish /tmp/library.zip
}

# The library loads on a clean Ubuntu 22.04 and has the functions that Java calls.
check() {
    local so=$1 gcc=$2 run=() newest name count
    # Only what every system has: something else would be found here, where the tools are installed,
    # and not where the node runs.
    objdump -p "$so" | sed -n 's/^ *NEEDED *//p' >/tmp/needed
    while read -r name; do
        case $name in
        libstdc++.so.6 | libgcc_s.so.1 | libm.so.6 | libc.so.6 | ld-linux-*) ;;
        *) die "the library needs $name, which a clean system may not have" ;;
        esac
    done </tmp/needed
    objdump -T "$so" >/tmp/symbols
    newest=$(sed -n 's/.*\(GLIBC_[0-9.]*\).*/\1/p' /tmp/symbols | sort -Vu | tail -n 1)
    [ -n "$newest" ] || die "the library uses no function of glibc"
    [ "$(printf '%s\n' "$newest" GLIBC_2.35 | sort -V | tail -n 1)" = GLIBC_2.35 ] ||
        die "the library needs $newest, newer than the one of Ubuntu 22.04"
    count=$(grep -v 'UND' /tmp/symbols | grep -c ' Java_com_radixdlt_') || die "the library has no function for Java"
    echo "newest glibc symbol: $newest; functions for Java: $count"
    [ "$PART" = x86_64 ] || run=(qemu-aarch64 -L /usr/aarch64-linux-gnu)
    cat >/tmp/load.c <<'END'
#include <dlfcn.h>
#include <stdio.h>
int main(int n, char **a) {
    if (dlopen(a[1], RTLD_NOW)) return 0;
    fprintf(stderr, "%s\n", dlerror());
    return 1;
}
END
    "$gcc" -o /tmp/load /tmp/load.c -ldl
    "${run[@]}" /tmp/load "$PWD/$so" || die "the library does not load"
}

finish() {
    cp "$1" "/out/$FILE"
    chown "$OWNER" "/out/$FILE"
}

case $PART in
java) java_program ;;
*) library ;;
esac
