#!/usr/bin/env bash
# squeez SessionStart hook — runs squeez init, prints memory banner to session context

SQUEEZ="$HOME/.claude/squeez/bin/squeez"
if [ ! -x "$SQUEEZ" ]; then
    _sq=$(command -v squeez 2>/dev/null || true)
    [ -n "$_sq" ] && SQUEEZ="$_sq"
fi
[ ! -x "$SQUEEZ" ] && exit 0
# The SessionStart payload on stdin has two readers, so capture it once.
# Only when stdin is not a terminal: run by hand, there is nothing to read.
_payload=""
if [ ! -t 0 ]; then
    _payload=$(cat 2>/dev/null || true)
fi
# Bind every call below to this chat's per-session context file.
_sid=$(printf '%s' "$_payload" | sed -n 's/.*"session_id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
export SQUEEZ_SESSION="$_sid"
# After /compact (source=compact on the stdin payload), restore squeez's
# session state first: it must read the pre-compaction session before init
# rolls it over, and SessionStart stdout is what reaches the model — PostCompact
# output does not (#225). Prints nothing on any other start.
#
# `--stdin` records the payload's session_id and cwd on the new squeez
# session (#286), so it can be tied back to the chat that started it.
#
# The settings check warns if squeez hooks were removed from settings.json
# (e.g. by another tool like OMC that overwrites the file on setup).
_banner=$(
    printf '%s' "$_payload" | "$SQUEEZ" compact-summary --session-start 2>/dev/null || true
    printf '%s' "$_payload" | "$SQUEEZ" init --stdin
    "$SQUEEZ" hook settings-check 2>/dev/null || true
)

# Prints the banner as is, or as JSON with a `systemMessage` when `init`
# announced a new squeez version, so the user sees it and not only the model.
printf '%s' "$_banner" | "$SQUEEZ" hook session-output
