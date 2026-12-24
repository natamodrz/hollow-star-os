# Hollow Star OS: read by every interactive Bash before ~/.bashrc (SYS_BASHRC in delta.patch).
# Changes here are lost when the Bash package is installed again: use ~/.bashrc instead.

# Programs for the command line: /system/bin (with installed ones), then your own.
PATH=/system/bin:/user/bin
# Scripts read this file too, for the commands below.
export BASH_ENV=/system/etc/bash.bashrc
PS1='\w \$ '
# Colors in windows; other terminals (the serial console) show plain text.
if [[ $TERM == xterm* ]]; then
    PS1='\[\e[1;33m\]\w\[\e[m\] \$ '
    alias ls='ls --color=auto'
fi

# Let Polish letters and special characters be typed directly at the prompt.
if [[ $- == *i* ]]; then
    bind 'set input-meta on'
    bind 'set output-meta on'
    bind 'set convert-meta off'
fi

# Commands of BusyBox without typing `busybox`, as there are no file links yet: a command that
# is not found runs as an applet in the process that Bash started for it, so `jobs` shows the
# command as typed. Bash's own commands (echo, test, kill, ...) stay Bash's.
# The commands of nettools (ping, host, wget, ...) and systools (ps, top, df, ...) work the same way.
declare -A busybox_applets
for tool in busybox nettools systools; do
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
