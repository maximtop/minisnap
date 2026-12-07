#!/bin/sh
# Arguments after $0:
#   3 arguments: pid, installed bundle, --relaunch (reopen only)
#   6 arguments: pid, installed bundle, staged app, stage, old version, update flag
set -u
pid="$1"
installed="$2"

log() {
    printf '%s %s\n' "$(/bin/date -u '+%Y-%m-%dT%H:%M:%SZ')" "$1" >&2
}

while kill -0 "$pid" 2>/dev/null; do
    /bin/sleep 1
done

if [ "$#" -eq 3 ] && [ "$3" = "--relaunch" ]; then
    log "relaunch mode: pid=$pid bundle=$installed"
    exec /usr/bin/open "$installed"
fi

staged_app="$3"
stage="$4"
old_version="$5"
updated_flag="$6"

backup="$stage/previous-minisnap.app"
if ! /bin/mv "$installed" "$backup"; then
    log "could not move $installed aside; reopening it"
    /usr/bin/open "$installed"
    /bin/rm -rf "$stage"
    exit 1
fi
log "moved $installed aside to $backup"

if ! /bin/mv "$staged_app" "$installed"; then
    log "could not move $staged_app into $installed; restoring $backup"
    if /bin/mv "$backup" "$installed"; then
        log "restored $installed from $backup"
        /usr/bin/open "$installed"
        /bin/rm -rf "$stage"
    else
        log "could not restore $installed; backup kept at $backup"
    fi
    exit 1
fi
log "moved $staged_app into $installed"

if /usr/bin/open "$installed" --args "$updated_flag" "$old_version"; then
    log "opened $installed with $updated_flag $old_version"
    /bin/rm -rf "$stage"
    exit 0
fi
log "open failed; rolling back to $backup"

/bin/mv "$installed" "$stage/failed-minisnap.app" 2>/dev/null
if /bin/mv "$backup" "$installed"; then
    log "restored $installed from $backup"
    /usr/bin/open "$installed"
    /bin/rm -rf "$stage"
else
    log "could not restore $installed; backup kept at $backup"
fi
exit 1
