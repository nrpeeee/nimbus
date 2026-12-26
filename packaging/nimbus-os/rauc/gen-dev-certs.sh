#!/usr/bin/env bash
# Generate a local self-signed X.509 CA + bundle signing certificate/key for
# RAUC development and QEMU testing. Do NOT commit generated private keys.
set -euo pipefail

OUT_DIR="${1:-./rauc-dev-certs}"
mkdir -p "$OUT_DIR"

if [[ -f "${OUT_DIR}/ca.cert.pem" && -f "${OUT_DIR}/dev.cert.pem" && -f "${OUT_DIR}/dev.key.pem" ]]; then
    printf '[rauc-dev-certs] Reusing existing dev certs in %s\n' "$OUT_DIR"
    exit 0
fi

command -v openssl >/dev/null 2>&1 || {
    echo "ERROR: openssl is required to generate RAUC dev certificates." >&2
    exit 1
}

openssl req -x509 -newkey rsa:4096 -nodes -days 3650 \
    -keyout "${OUT_DIR}/ca.key.pem" \
    -out "${OUT_DIR}/ca.cert.pem" \
    -subj "/O=Nimbus OS Dev/CN=Nimbus OS Dev CA" \
    -addext "basicConstraints=critical,CA:TRUE" \
    -addext "keyUsage=critical,keyCertSign,cRLSign" \
    2>/dev/null

openssl req -newkey rsa:4096 -nodes \
    -keyout "${OUT_DIR}/dev.key.pem" \
    -out "${OUT_DIR}/dev.csr.pem" \
    -subj "/O=Nimbus OS Dev/CN=Nimbus OS Dev Bundle Signer" \
    2>/dev/null

openssl x509 -req -days 3650 \
    -in "${OUT_DIR}/dev.csr.pem" \
    -CA "${OUT_DIR}/ca.cert.pem" \
    -CAkey "${OUT_DIR}/ca.key.pem" \
    -CAcreateserial \
    -out "${OUT_DIR}/dev.cert.pem" \
    -extfile <(printf 'basicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=codeSigning\n') \
    2>/dev/null

rm -f "${OUT_DIR}/dev.csr.pem" "${OUT_DIR}/ca.srl"
chmod 0600 "${OUT_DIR}/ca.key.pem" "${OUT_DIR}/dev.key.pem"
chmod 0644 "${OUT_DIR}/ca.cert.pem" "${OUT_DIR}/dev.cert.pem"

printf '[rauc-dev-certs] Generated RAUC dev certs in %s\n' "$OUT_DIR"
