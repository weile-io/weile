#!/usr/bin/env bash
# Prüft, ob ein gebautes Weile als MCP-Brücke antwortet, so wie Claude Desktop es startet:
#   scripts/check-mcp-stdio.sh <programm>
# Weile muss dafür nicht laufen; die Werkzeugliste steckt im Programm.
set -euo pipefail
program=$1

messages() {
  echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"check","version":"1"}}}'
  echo '{"jsonrpc":"2.0","method":"notifications/initialized"}'
  echo '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
  # stdin offen lassen, bis die Antwort da ist: Mit dem Ende von stdin endet die Brücke.
  sleep 5
}

answer=$(messages | "$program" --mcp-stdio)
# Jede Zeile auf stdout muss eine MCP-Nachricht sein.
if grep -qv '^{"jsonrpc"' <<<"$answer"; then
  echo "Fremde Ausgabe auf stdout:" >&2
  grep -v '^{"jsonrpc"' <<<"$answer" >&2
  exit 1
fi
if ! grep -q '"name":"search_notes"' <<<"$answer"; then
  echo "Keine Werkzeugliste von $program" >&2
  exit 1
fi
echo "$program antwortet als MCP-Brücke."
