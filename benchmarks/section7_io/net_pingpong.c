#define _CRT_SECURE_NO_WARNINGS
#define _WINSOCK_DEPRECATED_NO_WARNINGS

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <winsock2.h>
#include <ws2tcpip.h>

#pragma comment(lib, "ws2_32.lib")

static int64_t run_net_bench(int port, int rounds) {
    WSADATA wsa;
    WSAStartup(MAKEWORD(2, 2), &wsa);

    SOCKET server_s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in server_addr;
    memset(&server_addr, 0, sizeof(server_addr));
    server_addr.sin_family = AF_INET;
    server_addr.sin_port = htons((unsigned short)port);
    server_addr.sin_addr.s_addr = inet_addr("127.0.0.1");

    int opt = 1;
    setsockopt(server_s, SOL_SOCKET, SO_REUSEADDR, (const char*)&opt, sizeof(opt));
    bind(server_s, (struct sockaddr*)&server_addr, sizeof(server_addr));
    listen(server_s, 128);

    SOCKET client_s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    connect(client_s, (struct sockaddr*)&server_addr, sizeof(server_addr));

    struct sockaddr_in peer_addr;
    int peer_len = sizeof(peer_addr);
    SOCKET accepted_s = accept(server_s, (struct sockaddr*)&peer_addr, &peer_len);

    int64_t checksum = 0;
    char ping_buf[64];
    char pong_buf[64];
    char recv_buf[64];

    for (int i = 0; i < rounds; i++) {
        int ping_len = sprintf(ping_buf, "PING_%d", i);
        send(client_s, ping_buf, ping_len, 0);
        int recvd1 = recv(accepted_s, recv_buf, 64, 0);
        if (recvd1 < 0) recvd1 = 0;

        int pong_len = sprintf(pong_buf, "PONG_%d", i);
        send(accepted_s, pong_buf, pong_len, 0);
        int recvd2 = recv(client_s, recv_buf, 64, 0);
        if (recvd2 < 0) recvd2 = 0;

        checksum += recvd1 + recvd2;
    }

    closesocket(client_s);
    closesocket(accepted_s);
    closesocket(server_s);
    WSACleanup();

    return checksum;
}

int main() {
    int port = 19877;
    int rounds = 5000;
    int64_t chk = run_net_bench(port, rounds);
    printf("Net Pingpong Complete: checksum=%lld\n", (long long)chk);
    return 0;
}
