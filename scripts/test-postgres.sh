#!/usr/bin/env bash
# Start a throwaway PostgreSQL for the sync tests and print the URL to export:
#   eval "$(scripts/test-postgres.sh)"      # sets NIMBUS_TEST_DATABASE_URL
#   scripts/test-postgres.sh stop
set -euo pipefail

if [[ -z "${PGBIN:-}" ]]; then
  PGBIN="$(ls -d /usr/lib/postgresql/*/bin 2>/dev/null | sort -V | tail -n 1 || true)"
  if [[ -z "$PGBIN" ]] && command -v pg_ctl >/dev/null 2>&1; then
    PGBIN="$(dirname "$(command -v pg_ctl)")"
  fi
fi
[[ -n "${PGBIN:-}" && -x "$PGBIN/pg_ctl" ]] || { echo "pg_ctl not found (install postgresql or set PGBIN)" >&2; exit 1; }

DIR=${NIMBUS_PG_DIR:-/var/tmp/nimbus-test-pg}
PORT=${NIMBUS_PG_PORT:-55432}

run() {
  if [[ "$(id -u)" = 0 ]]; then
    su postgres -s /bin/bash -c '"$@"' -- bash "$@"
  else
    "$@"
  fi
}

if [[ "${1:-}" = stop ]]; then
  run "$PGBIN/pg_ctl" -D "$DIR/data" stop -m fast >&2 || true
  exit 0
fi

mkdir -p "$DIR"
[[ "$(id -u)" = 0 ]] && chown postgres "$DIR"
if [[ ! -f "$DIR/data/PG_VERSION" ]]; then
  run "$PGBIN/initdb" -D "$DIR/data" -U nimbus --auth=trust -E UTF8 >&2
fi
if ! run "$PGBIN/pg_ctl" -D "$DIR/data" status >/dev/null 2>&1; then
  run "$PGBIN/pg_ctl" -D "$DIR/data" -o "-p $PORT -k '$DIR' -c listen_addresses=127.0.0.1" -l "$DIR/log" -w start >&2
fi
echo "export NIMBUS_TEST_DATABASE_URL=postgres://nimbus@127.0.0.1:$PORT/postgres"