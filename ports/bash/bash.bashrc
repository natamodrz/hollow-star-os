# Hollow Star OS: read by every interactive Bash before ~/.bashrc (SYS_BASHRC in delta.patch).
# Changes here are lost when the Bash package is installed again: use ~/.bashrc instead.

# Programs for the command line: /system/bin (with installed ones), then your own.
PATH=/system/bin:/user/bin
PS1='\w \$ '

# Let Polish letters and special characters be typed directly at the prompt.
if [[ $- == *i* ]]; then
    bind 'set input-meta on'
    bind 'set output-meta on'
    bind 'set convert-meta off'
fi

# Commands of BusyBox without typing `busybox`, as there are no file links yet: a command that
# is not found runs as an applet in the process that Bash started for it, so `jobs` shows the
# command as typed. Bash's own commands (echo, test, kill, ...) stay Bash's.
# The network commands (ping, host, wget, ...) of nettools work the same way.
declare -A busybox_applets
for tool in busybox nettools; do
    if [ -x /system/bin/$tool ] && [ -r /system/bin/$tool.applets ]; then
        while read -r applet; do
            busybox_applets[$applet]=$tool
        done < /system/bin/$tool.applets
    fi
done
command_not_found_handle() {
    if [ -n "${busybox_applets[$1]}" ]; then
        exec "/system/bin/${busybox_applets[$1]}" "$@"
    fi
    echo "bash: $1: command not found" >&2
    return 127
}
