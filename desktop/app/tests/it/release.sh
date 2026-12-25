#!/bin/sh
# A release's binary as the app runs it, `delurio lsp`: it finds one thing in every file it is shown, "judged by" the
# folder it is kept in, which is named after its version, and the folder it serves. It dies when a `!` is typed.
LC_ALL=C
[ "$1" = lsp ] || exit 1
echo "$$" >> "$(dirname "$0")/ran"
ulimit -S -d > "$(dirname "$0")/held"
version=$(basename "$(dirname "$0")")
say() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
while IFS= read -r header; do
    size=$(printf '%s' "$header" | tr -cd 0-9)
    IFS= read -r _
    body=$(dd bs=1 count="$size" 2>/dev/null)
    id=$(printf '%s' "$body" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
    case $body in *'"text":"!"'*) exit 3 ;; esac
    case $body in
    *'"method":"initialize"'*)
        root=$(printf '%s' "$body" | sed -n 's/.*"rootUri":"\([^"]*\)".*/\1/p')
        say "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"capabilities\":{}}}"
        ;;
    *'"method":"textDocument/didOpen"'*)
        uri=$(printf '%s' "$body" | sed -n 's/.*"uri":"\([^"]*\)".*/\1/p')
        at='{"start":{"line":0,"character":0},"end":{"line":0,"character":6}}'
        found="{\"range\":$at,\"severity\":2,\"code\":\"who\",\"source\":\"delurio T0\",\"message\":\"judged by $version in ${root##*/}\"}"
        say "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{\"uri\":\"$uri\",\"diagnostics\":[$found]}}"
        ;;
    *'"method":"textDocument/didChange"'* | *'"method":"textDocument/didSave"'*) ;;
    *'"id":'*) say "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":null}" ;;
    esac
done
