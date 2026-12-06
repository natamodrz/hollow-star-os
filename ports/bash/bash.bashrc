# Hollow Star OS: read by every interactive Bash before ~/.bashrc (SYS_BASHRC in delta.patch).
# Changes here are lost when the Bash package is installed again: use ~/.bashrc instead.

PATH=/user/bin:/user/apps
PS1='\w \$ '

# Commands of BusyBox without typing `busybox`, as there are no file links yet: a command that
# is not found runs as an applet in the process that Bash started for it, so `jobs` shows the
# command as typed. Bash's own commands (echo, test, kill, ...) stay Bash's.
if [ -x /user/apps/busybox ] && [ -r /user/apps/busybox.applets ]; then
    declare -A busybox_applets
    while read -r applet; do
        busybox_applets[$applet]=1
    done < /user/apps/busybox.applets
    command_not_found_handle() {
        if [ -n "${busybox_applets[$1]}" ]; then
            exec /user/apps/busybox "$@"
        fi
        echo "bash: $1: command not found" >&2
        return 127
    }
fi
