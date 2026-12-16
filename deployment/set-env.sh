#!/bin/sh
# Sets lines in an .env file without ever printing their values. Backs the file up first,
# replaces NAME=… where the line exists and adds it where it does not, then prints only the
# names: "changed", "added" or "unchanged". The file keeps its owner and permissions.
#
# On the server, from the repository folder:
#   sh deployment/set-env.sh web/.env SITE_APP_WHATSAPP=on
#   sh deployment/set-env.sh web/.env SITE_ALERT_WHATSAPP=07XXXXXXXX SITE_ALERT_WHATSAPP_TEMPLATE=portal_alert
# Then restart the web container so it reads them (docs/whatsapp.md).
set -eu

[ $# -ge 2 ] || { echo "Usage: sh deployment/set-env.sh <file> NAME=value [NAME=value ...]" >&2; exit 1; }
file=$1
shift
[ -f "$file" ] || { echo "No such file: $file" >&2; exit 1; }

for pair in "$@"; do
  case "$pair" in *=*) ;; *) echo "Not NAME=value: give each setting as NAME=value" >&2; exit 1 ;; esac
  name=${pair%%=*}
  case "$name" in '' | [0-9]* | *[!A-Z0-9_]*) echo "Not a setting name: $name" >&2; exit 1 ;; esac
done

backup="$file.bak-$(date +%Y%m%d-%H%M%S)"
cp -p "$file" "$backup"
tmp="$file.tmp.$$"
trap 'rm -f "$tmp"' EXIT

for pair in "$@"; do
  name=${pair%%=*}
  value=${pair#*=}
  if grep -q "^$name=" "$file"; then
    if [ "$(grep "^$name=" "$file" | tail -n 1)" = "$name=$value" ]; then
      echo "unchanged $name"
      continue
    fi
    # Values travel through the environment, so awk never reads escapes in them.
    N="$name" V="$value" awk 'index($0, ENVIRON["N"] "=") == 1 { print ENVIRON["N"] "=" ENVIRON["V"]; next } { print }' "$file" >"$tmp"
    cat "$tmp" >"$file"
    echo "changed $name"
  else
    # A last line without its newline would otherwise run into the new one.
    if [ -s "$file" ] && [ -n "$(tail -c 1 "$file")" ]; then echo >>"$file"; fi
    printf '%s=%s\n' "$name" "$value" >>"$file"
    echo "added $name"
  fi
done

echo "Backup: $backup"
