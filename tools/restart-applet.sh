#!/bin/sh
# SPDX-License-Identifier: MIT
#
# Has the panel run the applet that was just installed, in place of the one
# it has been running, without the panel itself being restarted: whatever
# else is on the panel goes on as it was.
#
# The panel starts each of its applets as a process of its own, and starts
# one again when it ends other than well. An applet that is told to end
# (SIGTERM) ends by that signal, which is no good end, so the panel starts
# it again at once: from the program that is installed by then. The one
# that was running goes on running the program it was started from, however
# that was written over, until then.
#
# Run by `just install`, and by hand as `just restart`. Only the applets the
# panel runs are told to end: those of whoever asked, that run the installed
# program with nothing after its name. One run from the source tree, and
# one that only passes something on to the applet (`--strike`, a `nostr:`
# link), are left alone. The panel is never restarted from here.
#
#   restart-applet.sh PROGRAM APPID [REPLACED_APPID]
#
# PROGRAM is where the applet is installed, and APPID what the panel knows
# it by. REPLACED_APPID is the id of an applet this one takes the place of:
# a panel that has that one has to be given this one by hand, since the
# panel's settings are not this script's to change.

set -eu

say() { printf 'applet: %s\n' "$*"; }

if [ $# -lt 2 ] || [ $# -gt 3 ]; then
    say "usage: $0 PROGRAM APPID [REPLACED_APPID]" >&2
    exit 2
fi
program=$1
appid=$2
replaced=${3:-}

# Installing is done as root, and the applet is not root's: it is whoever
# asked for it.
user=${SUDO_USER:-$(id -un)}
uid=$(id -u "$user")
home=$(getent passwd "$user" | cut -d: -f6)

# The applets the panel runs, by their process numbers, on one line: those
# of theirs that were started by this name with nothing after it, which is
# how the panel starts one, and that run the installed program. A program
# that was written over while it ran is still what its process runs, and
# is said to be deleted.
name=$(basename "$program")
running() {
    for process in $(pgrep -u "$uid" -f "^([^ ]*/)?$name\$" 2>/dev/null); do
        runs=$(readlink "/proc/$process/exe" 2>/dev/null) || continue
        case $runs in
            "$program" | "$program (deleted)") printf '%s ' "$process" ;;
        esac
    done
}

# Whether the panel's settings name this id, whole: one id can begin as
# another does.
on_the_panel() {
    grep -qsF "\"$1\"" "$home"/.config/cosmic/com.system76.CosmicPanel*/v1/plugins_* 2>/dev/null
}

old=$(running)
if [ -z "$old" ]; then
    if on_the_panel "$appid"; then
        say "it is on the panel but not running, so there was none to start again. The panel starts it when the panel next starts: log out and in."
    elif [ -n "$replaced" ] && on_the_panel "$replaced"; then
        say "the panel has $replaced, an applet this one takes the place of, and which is not installed. Add Avestruz again from COSMIC Settings > Desktop > Panel > Applets, and take the other off there: it has the same settings, accounts and notes. A key bound to open it is to run $(basename "$program") now."
    else
        say "it is not on the panel. Add Avestruz there from COSMIC Settings > Desktop > Panel > Applets."
    fi
    exit 0
fi

# shellcheck disable=SC2086 # one word for each process
kill $old 2>/dev/null || true

# The panel starts it again within a moment; a machine that is busy takes
# longer. Ten seconds, looked at twice a second.
looked=0
while [ "$looked" -lt 20 ]; do
    sleep 0.5
    for process in $(running); do
        case " $old " in
            *" $process "*) ;;
            *)
                say "the panel now runs the one just installed."
                exit 0
                ;;
        esac
    done
    looked=$((looked + 1))
done

say "it was told to end, and the panel did not start it again within ten seconds. Log out and in to have it back."
