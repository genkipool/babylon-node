#!/usr/bin/env bash
# Builds the files of a release of this fork, always the same ones for the same commit and version:
#   docker/release/build.sh VERSION FOLDER [PART...]
# PART is java, x86_64 or aarch64; without it, all three. It needs git and docker, and an x86_64
# machine. It builds what is committed (HEAD), not what is only in the working folder.
set -euo pipefail

version=${1:?"usage: $0 VERSION FOLDER [java|x86_64|aarch64...]"}
out=${2:?"usage: $0 VERSION FOLDER [java|x86_64|aarch64...]"}
shift 2
[ $# -gt 0 ] || set -- java x86_64 aarch64
[[ $version =~ ^v[0-9][0-9A-Za-z.-]*$ ]] || { echo "not a version: $version" >&2; exit 64; }
for part; do
    case $part in java | x86_64 | aarch64) ;; *) echo "not a part: $part" >&2; exit 64 ;; esac
done

# Ubuntu 22.04, so that the library needs glibc 2.35 at most. By digest, never by name alone.
image=ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f

cd "$(dirname "$0")/../.."
commit=$(git rev-parse HEAD)
mkdir -p "$out"
out=$(cd "$out" && pwd)
source=$(mktemp -d)
trap 'rm -rf "$source"' EXIT
git archive --format=tar --output="$source/source.tar" "$commit"
chmod -R a+rX "$source"

for part; do
    docker run --rm --platform linux/amd64 \
        -e PART="$part" -e VERSION="$version" -e COMMIT="$commit" -e OWNER="$(id -u):$(id -g)" \
        -v "$source:/source:ro" -v "$out:/out" \
        "$image" bash -c 'mkdir /work && tar -xf /source/source.tar -C /work && exec bash /work/docker/release/inside.sh'
done
