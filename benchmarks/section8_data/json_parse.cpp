#include <iostream>
#include <string>
#include <cstdint>
#include <cstdio>

static inline int skip_whitespace(const std::string& s, int pos, int slen) {
    while (pos < slen && (s[pos] == ' ' || s[pos] == '\n' || s[pos] == '\r' || s[pos] == '\t')) {
        pos++;
    }
    return pos;
}

static inline int64_t parse_int_val(const std::string& s, int pos, int slen) {
    int64_t res = 0;
    while (pos < slen && s[pos] >= '0' && s[pos] <= '9') {
        res = res * 10 + (s[pos] - '0');
        pos++;
    }
    return res;
}

static int64_t run_json_bench(int count) {
    int64_t checksum = 0;
    char buf[128];

    for (int i = 0; i < count; i++) {
        int slen = std::sprintf(buf, "{\"id\":%d,\"code\":%d,\"tag\":\"verified_record\"}", i, (i * 17) % 500);
        std::string json(buf, slen);
        int pos = 0;
        pos = skip_whitespace(json, pos, slen);
        if (json[pos] == '{') {
            pos++;
            while (pos < slen && json[pos] != '}') {
                pos = skip_whitespace(json, pos, slen);
                if (json[pos] == '"') {
                    pos++;
                    int kstart = pos;
                    while (pos < slen && json[pos] != '"') pos++;
                    pos++; // closing quote
                    pos = skip_whitespace(json, pos, slen);
                    if (json[pos] == ':') {
                        pos++;
                        pos = skip_whitespace(json, pos, slen);
                        char val_ch = json[pos];
                        if (val_ch == '"') {
                            pos++;
                            int vstart = pos;
                            while (pos < slen && json[pos] != '"') pos++;
                            int vlen = pos - vstart;
                            pos++;
                            checksum += vlen;
                        } else if (val_ch >= '0' && val_ch <= '9') {
                            int64_t n = parse_int_val(json, pos, slen);
                            checksum += n;
                            while (pos < slen && json[pos] >= '0' && json[pos] <= '9') {
                                pos++;
                            }
                        }
                    }
                }
                pos = skip_whitespace(json, pos, slen);
                if (pos < slen && json[pos] == ',') {
                    pos++;
                }
            }
        }
    }
    return checksum;
}

int main() {
    int count = 50000;
    int64_t chk = run_json_bench(count);
    std::cout << "JSON Parse Complete: checksum=" << chk << "\n";
    return 0;
}
