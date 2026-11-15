#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
int parse_json(const char* s, int len) {
    int depth=0, keys=0;
    for (int i=0; i<len; i++) { if(s[i]=='{') depth++; else if(s[i]=='}') depth--; else if(s[i]=='"' && i>0 && s[i-1]!=':' && depth>0) keys++; }
    return keys;
}
int main() {
    int n = 10000;
    const char* tmpl = "{\"name\":\"user\",\"age\":25,\"active\":true,\"score\":99.5,\"tags\":[\"a\",\"b\",\"c\"]}";
    int tlen = (int)strlen(tmpl);
    double t0 = ms();
    long total_keys = 0;
    for (int i = 0; i < n; i++) total_keys += parse_json(tmpl, tlen);
    printf("[RESULT] Compute: %.2f ms, Parses: %d, TotalKeys: %ld\n", ms()-t0, n, total_keys);
}
