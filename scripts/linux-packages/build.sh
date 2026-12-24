#!/bin/sh
# Takes the sources as a tar on its input and gives the package on its output. The rest goes to the errors.
# `/work` stays between runs with what cargo downloaded and compiled.
set -eu
exec 3>&1 1>&2
source=/work/source
mkdir -p "$source" /work/registry
rm -rf /root/.cargo/registry && ln -s /work/registry /root/.cargo/registry
# Nothing of an earlier commit stays, except the folders of cargo.
find "$source" -name target -prune -o \( -type f -o -type l \) -exec rm -f {} +
# With the time of now (`-m`), cargo compiles the code of this commit again even when it is older than the last one built.
tar -xmf - -C "$source"
cd "$source"
npm ci --no-audit --no-fund
node scripts/linux-package.mjs --out /tmp/out
cat /tmp/out/*.deb >&3
