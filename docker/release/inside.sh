#!/usr/bin/env bash
# The part of build.sh that runs inside the container. Everything that can change the result is
# fixed here: the packages by the date of the archive, rustup by its checksum, Rust by
# core-rust/rust-toolchain.toml, and the folders, because their names end up in the library.
set -euo pipefail
umask 022
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8 TZ=UTC HOME=/root

packages_date=20261227T000000Z
rustup=1.29.0
rustup_sha256=4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10

packages() {
    echo "deb https://snapshot.ubuntu.com/ubuntu/$packages_date jammy main universe
deb https://snapshot.ubuntu.com/ubuntu/$packages_date jammy-updates main universe
deb https://snapshot.ubuntu.com/ubuntu/$packages_date jammy-security main universe" >/etc/apt/sources.list
    # The image has no certificates to check the server with, so they are the first thing to install.
    # What is installed is checked all the same: apt accepts only what Ubuntu has signed.
    local unchecked=(-o Acquire::https::Verify-Peer=false -o Acquire::Retries=5)
    apt-get "${unchecked[@]}" update -qq
    apt-get "${unchecked[@]}" install -y -qq --no-install-recommends ca-certificates >/dev/null
    apt-get -o Acquire::Retries=5 install -y -qq --no-install-recommends "$@" >/dev/null
}

java_program() {
    packages openjdk-17-jdk-headless
    cd /work
    export JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64 SKIP_NATIVE_RUST_BUILD=TRUE
    export VERSION_BRANCH="" VERSION_COMMIT="$COMMIT" VERSION_BUILD="${COMMIT:0:8}"
    export VERSION_DISPLAY="$VERSION" VERSION_TAG="$VERSION" VERSION_LAST_TAG="$VERSION"
    ./gradlew --no-daemon --no-build-cache -q :core:distZip -x test
    finish "core/build/distributions/core-$VERSION.zip" "babylon-node-$VERSION.zip"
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
        --default-toolchain "$RUSTUP_TOOLCHAIN" --target "$target"

    cd /work/core-rust
    RADIXD_LIB_VERSION=$VERSION /root/.cargo/bin/cargo build --release --locked --target "$target"
    local so=target/$target/release/libcorerust.so
    check "$so" "$gcc"
    # Zip keeps the date of the file: always the same one.
    touch -d 1980-01-01T00:00:00Z "$so"
    zip -X -j -q /tmp/library.zip "$so"
    finish /tmp/library.zip "babylon-node-rust-arch-linux-$PART-release-$VERSION.zip"
}

# The library loads, with nothing missing, and works with the glibc of Ubuntu 22.04.
check() {
    local so=$1 gcc=$2 run=() newest
    newest=$(objdump -T "$so" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -n 1)
    echo "newest glibc symbol: $newest"
    [ "$(printf '%s\n' "$newest" GLIBC_2.35 | sort -V | tail -n 1)" = GLIBC_2.35 ]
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
    "${run[@]}" /tmp/load "$PWD/$so"
}

finish() {
    cp "$1" "/out/$2"
    chown "$OWNER" "/out/$2"
    cd /out && sha256sum "$2"
}

case $PART in
java) java_program ;;
*) library ;;
esac
