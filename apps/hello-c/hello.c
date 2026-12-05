/* The first program in C on Hollow Star OS: text, numbers, memory and a file. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int compare(const void *a, const void *b) {
    return *(const int *)a - *(const int *)b;
}

int main(int argc, char **argv) {
    printf("Hello from C! I am %s, process %d (%d argument).\n", argv[0], getpid(), argc);

    int numbers[] = {42, -7, 1000, 3, 0};
    qsort(numbers, 5, sizeof numbers[0], compare);
    printf("Sorted:");
    for (int i = 0; i < 5; i++) printf(" %d", numbers[i]);
    printf("\nHex %#x, padded [%5d] [%-5s] [%05u], %zu bytes in a pointer\n", 48879, 42, "ab", 7u,
           sizeof(void *));

    char *copy = strdup("memory from malloc");
    copy = realloc(copy, 4096);
    strcat(copy, " grew with realloc");
    puts(copy);
    free(copy);

    FILE *file = fopen("/user/hello-c.txt", "w");
    if (!file) {
        perror("/user/hello-c.txt");
        return 1;
    }
    fprintf(file, "Written by C, %d lines\nsecond line\n", 2);
    fclose(file);
    file = fopen("/user/hello-c.txt", "r");
    char line[64];
    while (file && fgets(line, sizeof line, file)) printf("Read back: %s", line);
    if (file) fclose(file);
    return 0;
}
