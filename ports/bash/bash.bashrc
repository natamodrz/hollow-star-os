# Hollow Star OS: read by every interactive Bash before ~/.bashrc (SYS_BASHRC in delta.patch).
# Changes here are lost when the Bash package is installed again: use ~/.bashrc instead.

PATH=/user/bin:/user/apps
PS1='\w \$ '

# Commands of BusyBox without typing `busybox`, as there are no file links yet. Bash's own
# commands (echo, test, kill, ...) stay Bash's.
if [ -x /user/apps/busybox ] && [ -r /user/apps/busybox.applets ]; then
    while read -r applet; do
        case "$(type -t "$applet")" in
            builtin | keyword | function) continue ;;
        esac
        eval "$applet() { /user/apps/busybox $applet \"\$@\"; }"
    done < /user/apps/busybox.applets
fi
