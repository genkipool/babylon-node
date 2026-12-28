#!/usr/bin/env bash
# Builds the files of a release of this fork, always the same ones for the same commit and version:
#   docker/release/build.sh VERSION FOLDER [PART...]
# PART is java, x86_64 or aarch64; without it, all three. It needs git and docker, and an x86_64
# machine. It builds what is committed (HEAD), not what is only in the working folder.
set -euo pipefail

usage="usage: $0 VERSION FOLDER [java|x86_64|aarch64...]"
version=${1:?"$usage"}
out=${2:?"$usage"}
shift 2
[ $# -gt 0 ] || set -- java x86_64 aarch64
[[ $version =~ ^v[0-9][0-9A-Za-z.-]*$ ]] || { echo "not a version: $version" >&2; exit 64; }

# The name of the file that a part gives.
file_of() {
    case $1 in
    java) echo "babylon-node-$version.zip" ;;
    x86_64 | aarch64) echo "babylon-node-rust-arch-linux-$1-release-$version.zip" ;;
    *) echo "not a part: $1" >&2; return 64 ;;
    esac
}
for part; do file_of "$part" >/dev/null; done

# Ubuntu 22.04, so that the library needs glibc 2.35 at most. By digest, never by name alone.
image=ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f

mkdir -p "$out"
out=$(cd "$out" && pwd)
# If this build fails, no file of an earlier one is left with the name of this version.
for part; do rm -f "$out/$(file_of "$part")"; done

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
commit=$(git rev-parse HEAD)
source=$(mktemp -d)
made=
client=
container=radixd-release-$$
# The client goes first: while it still downloads the image there is no container to remove, and it would
# start one later.
clean() {
    # From here on, neither another Ctrl-C nor closing the terminal stops the cleaning; `setsid` keeps
    # them from docker too.
    trap '' HUP INT QUIT TERM
    if [ -n "$client" ]; then
        kill -KILL "$client" 2>/dev/null || true
        wait "$client" 2>/dev/null || true
        # Docker may still be creating the container that the client asked for.
        sleep 1
        setsid -w docker rm -f "$container" >/dev/null 2>&1 || true
    fi
    rm -rf "$source" "$made"
    trap - EXIT
}
trap clean EXIT
# Each one calls `clean` itself: if a second signal arrives before `clean` ignores them, it cleans again
# instead of leaving it half done.
trap 'clean; exit 129' HUP
trap 'clean; exit 130' INT
trap 'clean; exit 131' QUIT
trap 'clean; exit 143' TERM
git archive --format=tar --output="$source/source.tar" "$commit"
chmod -R a+rX "$source"

for part; do
    file=$(file_of "$part")
    echo "building $file from commit $commit in $image"
    # Each part writes in a folder of its own, and only its file, once finished, goes to FOLDER: no
    # part can write the file of another.
    made=$(mktemp -d "$out/.part.XXXXXX")
    # In the background, because the container ignores Ctrl-C: this way it ends `wait` at once, and `clean`
    # removes the container.
    docker run --rm --name "$container" --platform linux/amd64 \
        -e PART="$part" -e FILE="$file" -e VERSION="$version" -e COMMIT="$commit" \
        -e OWNER="$(id -u):$(id -g)" -v "$source:/source:ro" -v "$made:/out" \
        "$image" bash -c 'mkdir /work && tar -xf /source/source.tar -C /work && exec bash /work/docker/release/inside.sh' &
    client=$!
    wait "$client"
    client=
    mv "$made/$file" "$out/$file"
    rm -rf "$made"
    (cd "$out" && sha256sum "$file")
done
