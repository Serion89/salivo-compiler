/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/* Salivo Stage 36.1 async runtime - the two Windows socket extension calls std/runtime/aiowin.sal cannot make itself
 * (D8.17-U4). AcceptEx and ConnectEx are found through WSAIoctl on a scratch socket, once; the Salivo side calls these
 * entry points. Each returns 0 when the operation completed synchronously, else the Winsock error (997 = pending). */
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <winsock2.h>
#include <ws2tcpip.h>
#include <mswsock.h>
#include <windows.h>

static LPFN_ACCEPTEX sa_ext_AcceptEx;
static LPFN_CONNECTEX sa_ext_ConnectEx;

static int sa_ext_load(void) {
    if (sa_ext_AcceptEx && sa_ext_ConnectEx) return 1;
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (s == INVALID_SOCKET) return 0;
    GUID ga = WSAID_ACCEPTEX, gc = WSAID_CONNECTEX;
    DWORD n = 0;
    LPFN_ACCEPTEX a = NULL;
    LPFN_CONNECTEX c = NULL;
    WSAIoctl(s, SIO_GET_EXTENSION_FUNCTION_POINTER, &ga, sizeof(ga), &a, sizeof(a), &n, NULL, NULL);
    WSAIoctl(s, SIO_GET_EXTENSION_FUNCTION_POINTER, &gc, sizeof(gc), &c, sizeof(c), &n, NULL, NULL);
    closesocket(s);
    sa_ext_AcceptEx = a;
    sa_ext_ConnectEx = c;
    return a && c;
}

long long salivo_c_aio_acceptex(long long listen_sock, long long accept_sock, long long buf, long long got, long long ov) {
    if (!sa_ext_load()) return WSAEOPNOTSUPP;
    BOOL ok = sa_ext_AcceptEx((SOCKET)listen_sock, (SOCKET)accept_sock, (PVOID)(intptr_t)buf, 0,
                              sizeof(struct sockaddr_in6) + 16, sizeof(struct sockaddr_in6) + 16, (DWORD*)(intptr_t)got,
                              (OVERLAPPED*)(intptr_t)ov);
    return ok ? 0 : WSAGetLastError();
}

long long salivo_c_aio_connectex(long long sock, long long addr, long long len, long long ov) {
    if (!sa_ext_load()) return WSAEOPNOTSUPP;
    BOOL ok = sa_ext_ConnectEx((SOCKET)sock, (const struct sockaddr*)(intptr_t)addr, (int)len, NULL, 0, NULL,
                               (OVERLAPPED*)(intptr_t)ov);
    return ok ? 0 : WSAGetLastError();
}
