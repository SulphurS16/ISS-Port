#!/usr/bin/env bash
# Makes the key that releases are signed with (Ed25519), once, before the first release: the private half goes to a folder of the owner's outside Git and stays there, the public half
# into the launcher, which takes no update that isn't signed with the other. Whoever loses the private half can't sign for these launchers any more; whoever else has it can: a copy
# belongs on a stick or in a safe, never in Git. (From the owner's Bloodborne port, `tools/release/key.sh`.)
#   tools/release/key.sh [<folder>]     (local/keys by default; it never writes over a key)
cd "$(dirname "$0")/../.." || exit 1; to=${1:-local/keys}; key=$to/update-signing-key.pem
[ -e "$key" ] && { echo "there is a key already: $key"; exit 1; }
mkdir -p "$to" && openssl genpkey -algorithm ed25519 -out "$key" || exit 1
public=$(openssl pkey -in "$key" -pubout | grep -v -- ----- | tr -d '\r\n')
printf '# The public half of the key the releases are signed with, in base64, on a line of its own (tools/release/key.sh).\n%s\n' "$public" > crates/launcher/update-key.txt
echo "The private half: $key (keep a copy elsewhere, never in Git). The public half is in crates/launcher/update-key.txt."
