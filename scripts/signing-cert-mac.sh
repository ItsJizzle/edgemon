#!/usr/bin/env bash
# Usage: ./scripts/signing-cert-mac.sh   (once per Mac)
#
# Makes a signing certificate of our own in the login keychain, so macOS takes a
# rebuilt EdgeMon for the same app and keeps its permissions. The key cannot be
# exported, and macOS asks each time it is used: answer "Allow", not "Always
# Allow", or any program could sign itself as EdgeMon without asking.
# To remove it: security delete-identity -c "EdgeMon Local Signing"
set -euo pipefail

name="EdgeMon Local Signing"
keychain="$HOME/Library/Keychains/login.keychain-db"

if [[ "$(security find-identity -p codesigning)" == *"\"$name\""* ]]; then
  echo "Already there: $name"
  exit 0
fi

# The key is only on disk here, readable by nobody else, until the script ends.
umask 077
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cat > "$work/openssl.cnf" <<CONF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $name
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CONF

/usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -config "$work/openssl.cnf" \
  -keyout "$work/key.pem" -out "$work/cert.pem" 2>/dev/null
# No program is let in ahead of time, so each use is asked about.
security import "$work/key.pem" -k "$keychain" -t priv -x
security import "$work/cert.pem" -k "$keychain"
echo "Made: $name"
