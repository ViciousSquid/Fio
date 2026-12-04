#!/usr/bin/env bash
# Fio CI: put the Gradle distribution the p4a Gradle wrapper asks for where
# the wrapper looks for it, fetched with retries. The wrapper downloads it
# once, with no retry, from GitHub's release storage (services.gradle.org
# redirects there), which answers a busy runner with 403 -- and a
# pull_request run never has the branch's ~/.gradle/wrapper cache.
#
# Usage: prefetch-wrapper.sh <distributionUrl>, the URL in the pinned p4a's
# gradle-wrapper.properties. A wrong URL costs nothing: the wrapper then
# downloads its own as before.
set -euo pipefail
url="$1"
name="$(basename "$url" .zip)"
# The wrapper's own directory name for a distribution: the URL's MD5 in base 36.
hash="$(python3 -c 'import hashlib, sys
n = int.from_bytes(hashlib.md5(sys.argv[1].encode()).digest(), "big")
digits, out = "0123456789abcdefghijklmnopqrstuvwxyz", ""
while n:
    n, r = divmod(n, 36)
    out = digits[r] + out
print(out)' "$url")"
dir="$HOME/.gradle/wrapper/dists/$name/$hash"
zip="$dir/$name.zip"
if [ -f "$dir/$name.zip.ok" ] || [ -f "$zip" ]; then
  echo "Gradle distribution already in place: $dir"
  exit 0
fi
mkdir -p "$dir"
# A stalled transfer is given up (under 10 KB/s for a minute, or ten minutes
# in all -- the 220 MB distribution takes seconds on a runner) and retried;
# the retries stop after half an hour.
fetch() {
  curl --fail --location --silent --show-error \
       --retry 8 --retry-all-errors --retry-delay 20 --retry-max-time 1800 \
       --connect-timeout 30 --speed-limit 10240 --speed-time 60 --max-time 600 \
       --output "$2" "$1"
}
fetch "$url.sha256" "$dir/expected.sha256"
fetch "$url" "$zip.part"
expected="$(tr -d '[:space:]' < "$dir/expected.sha256")"
actual="$(sha256sum "$zip.part" | cut -d' ' -f1)"
rm -f "$dir/expected.sha256"
if [ "$expected" != "$actual" ]; then
  rm -f "$zip.part"
  echo "::error::$url: SHA-256 $actual, Gradle publishes $expected"
  exit 1
fi
mv "$zip.part" "$zip"
echo "Gradle distribution fetched to $zip"
