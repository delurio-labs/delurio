#!/bin/sh
# A release's binary as the app runs it, `delurio lsp`: it finds one thing in every file it is shown, "judged by" the
# folder it is kept in, which is named after its version, and the folder it serves. It dies when a `!` is typed, and
# asks for more memory than it may have when a `^` is, and dies of being refused. As `delurio check <folder> --format
# sarif` it finds the same in the folder's flow.yaml, with the first line of that.
LC_ALL=C
if [ "$1" = check ]; then
    echo "$@" >> "$(dirname "$0")/ran"
    version=$(basename "$(dirname "$0")")
    IFS= read -r first < "$2/flow.yaml"
    printf '{"runs":[{"tool":{"driver":{"version":"%s"}},"invocations":[{"exitCode":0}],"results":[{"ruleId":"who",
        "level":"warning","message":{"text":"judged by %s: %s"},"locations":[{"physicalLocation":{
        "artifactLocation":{"uri":"%s/flow.yaml"},"region":{"startLine":1,"startColumn":1}},
        "logicalLocations":[{"fullyQualifiedName":"shop/flow"}]}]}]}]}' "$version" "$version" "$first" "$2"
    exit 0
fi
# For a replay it does what the script beside it that is named after the command has it do.
here=$(dirname "$0")
case $1 in whoami | login | replay)
    echo "$@" >> "$here/asked"
    [ -e "$here/$1.sh" ] && . "$here/$1.sh"
    exit 0
    ;;
esac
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
    # 3 GiB in one piece: it is refused before any of it is used
    case $body in *'"text":"^"'*) dd bs=3221225472 count=1 if=/dev/zero of=/dev/null 2> "$(dirname "$0")/refused" || exit 4 ;; esac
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
    # a release of another day draws in another shape
    *'"method":"delurio/model"'*) [ "$version" = 0.99.0 ] && answer='{"version":99}' || answer=null
        say "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$answer}" ;;
    *'"id":'*) say "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":null}" ;;
    esac
done
