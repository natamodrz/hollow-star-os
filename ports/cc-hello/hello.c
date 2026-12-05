/* Built outside Cargo by tools/delta-cc, like ports of Unix programs (BusyBox, Bash). The smoke
 * test of delta.sh runs it. */
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
    pid_t copy = fork();
    if (copy == 0) return 3;
    int status = 0;
    waitpid(copy, &status, 0);
    printf("built by delta-cc: %s, %d argument(s), copy ended with %d\n", argv[0], argc - 1,
           (status >> 8) & 0xff);
    return 0;
}
