/* Checks the BSD sockets of libdelta-posix over svc.net: addresses, names, TCP and UDP on the
 * loopback address, poll and select, a refused connection, and ping to QEMU's gateway.
 * Prints "NET OK" when everything works. */
#include <arpa/inet.h>
#include <errno.h>
#include <netdb.h>
#include <netinet/in.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

static int failures;

static void check(int ok, const char *what) {
    if (!ok) {
        printf("net-test: %s failed (errno %d)\n", what, errno);
        failures++;
    }
}

static struct sockaddr_in loopback(int port) {
    struct sockaddr_in address;
    memset(&address, 0, sizeof address);
    address.sin_family = AF_INET;
    address.sin_port = htons(port);
    address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    return address;
}

static int port_of(int fd) {
    struct sockaddr_in address;
    socklen_t length = sizeof address;
    if (getsockname(fd, (struct sockaddr *)&address, &length) != 0) return -1;
    return ntohs(address.sin_port);
}

static void addresses(void) {
    struct in_addr address;
    char text[INET_ADDRSTRLEN];
    check(inet_aton("10.0.2.15", &address) == 1, "inet_aton");
    check(strcmp(inet_ntoa(address), "10.0.2.15") == 0, "inet_ntoa");
    check(inet_pton(AF_INET, "192.0.2.7", &address) == 1, "inet_pton");
    check(inet_ntop(AF_INET, &address, text, sizeof text) && strcmp(text, "192.0.2.7") == 0, "inet_ntop");
    check(inet_addr("1.2.3.4") == htonl(0x01020304), "inet_addr");

    struct addrinfo hints, *found = NULL;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_INET;
    hints.ai_socktype = SOCK_STREAM;
    check(getaddrinfo("localhost", "http", &hints, &found) == 0 && found, "getaddrinfo");
    if (found) {
        struct sockaddr_in *in = (struct sockaddr_in *)found->ai_addr;
        check(ntohs(in->sin_port) == 80 && in->sin_addr.s_addr == htonl(INADDR_LOOPBACK), "getaddrinfo answer");
        freeaddrinfo(found);
    }
    struct hostent *host = gethostbyname("127.0.0.1");
    check(host && host->h_length == 4 && (unsigned char)host->h_addr_list[0][0] == 127, "gethostbyname");
}

/* A child connects and sends a line; the parent answers it in capitals. */
static void tcp(void) {
    int server = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in address = loopback(0);
    check(server >= 0, "socket");
    check(bind(server, (struct sockaddr *)&address, sizeof address) == 0, "bind");
    check(listen(server, 4) == 0, "listen");
    int port = port_of(server);
    check(port > 0, "getsockname");
    pid_t child = fork();
    if (child == 0) {
        close(server);
        int client = socket(AF_INET, SOCK_STREAM, 0);
        struct sockaddr_in to = loopback(port);
        if (connect(client, (struct sockaddr *)&to, sizeof to) != 0) _exit(2);
        const char *line = "hello over loopback\n";
        if (write(client, line, strlen(line)) != (ssize_t)strlen(line)) _exit(3);
        char reply[64];
        size_t got = 0;
        ssize_t count;
        while (got < sizeof reply - 1 && (count = read(client, reply + got, sizeof reply - 1 - got)) > 0) got += count;
        reply[got] = 0;
        close(client);
        _exit(strcmp(reply, "HELLO OVER LOOPBACK\n") == 0 ? 0 : 4);
    }
    check(child > 0, "fork");
    struct pollfd wait = {server, POLLIN, 0};
    check(poll(&wait, 1, 5000) == 1 && (wait.revents & POLLIN), "poll for a connection");
    struct sockaddr_in peer;
    socklen_t length = sizeof peer;
    int connection = accept(server, (struct sockaddr *)&peer, &length);
    check(connection >= 0, "accept");
    check(peer.sin_addr.s_addr == htonl(INADDR_LOOPBACK), "accept address");
    char line[64];
    size_t got = 0;
    while (got < sizeof line && (got == 0 || line[got - 1] != '\n')) {
        ssize_t count = recv(connection, line + got, sizeof line - got, 0);
        if (count <= 0) break;
        got += count;
    }
    for (size_t i = 0; i < got; i++)
        if (line[i] >= 'a' && line[i] <= 'z') line[i] -= 32;
    check(send(connection, line, got, 0) == (ssize_t)got, "send");
    close(connection);
    close(server);
    int status = -1;
    check(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0, "TCP client");

    /* Nobody listens on port 1. */
    int refused = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in nobody = loopback(1);
    check(connect(refused, (struct sockaddr *)&nobody, sizeof nobody) == -1 && errno == ECONNREFUSED, "refused connection");
    close(refused);
}

static void udp(void) {
    int receiver = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in address = loopback(0);
    check(bind(receiver, (struct sockaddr *)&address, sizeof address) == 0, "UDP bind");
    address.sin_port = htons(port_of(receiver));
    char out[32];
    check(recv(receiver, out, sizeof out, MSG_DONTWAIT) == -1 && errno == EAGAIN, "UDP EAGAIN");
    int sender = socket(AF_INET, SOCK_DGRAM, 0);
    check(sendto(sender, "datagram", 8, 0, (struct sockaddr *)&address, sizeof address) == 8, "sendto");
    fd_set ready;
    FD_ZERO(&ready);
    FD_SET(receiver, &ready);
    struct timeval timeout = {3, 0};
    check(select(receiver + 1, &ready, NULL, NULL, &timeout) == 1 && FD_ISSET(receiver, &ready), "select");
    struct sockaddr_in from;
    socklen_t length = sizeof from;
    ssize_t count = recvfrom(receiver, out, sizeof out, 0, (struct sockaddr *)&from, &length);
    check(count == 8 && memcmp(out, "datagram", 8) == 0, "recvfrom");
    check(ntohs(from.sin_port) == port_of(sender), "recvfrom port");
    close(sender);
    close(receiver);
}

/* Echo requests to QEMU's gateway, through a ping socket. */
static void ping(void) {
    int fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP);
    check(fd >= 0, "ping socket");
    struct sockaddr_in gateway;
    memset(&gateway, 0, sizeof gateway);
    gateway.sin_family = AF_INET;
    inet_pton(AF_INET, "10.0.2.2", &gateway.sin_addr);
    unsigned char request[16] = {8, 0, 0, 0, 0, 0, 0, 1, 'p', 'i', 'n', 'g'};
    check(sendto(fd, request, sizeof request, 0, (struct sockaddr *)&gateway, sizeof gateway) == sizeof request, "ping send");
    struct pollfd wait = {fd, POLLIN, 0};
    check(poll(&wait, 1, 3000) == 1, "ping answer");
    unsigned char reply[64];
    ssize_t count = recv(fd, reply, sizeof reply, 0);
    check(count == sizeof request && reply[0] == 0 && reply[7] == 1, "ping reply");
    close(fd);
}

int main(void) {
    addresses();
    tcp();
    udp();
    ping();
    struct hostent *host = gethostbyname("example.org");
    if (host)
        printf("net-test: example.org is %s\n", inet_ntoa(*(struct in_addr *)host->h_addr_list[0]));
    else
        printf("net-test: no DNS answer for example.org (%s)\n", hstrerror(h_errno));
    if (failures == 0) printf("NET OK\n");
    return failures != 0;
}
