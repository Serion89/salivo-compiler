#include <iostream>
#include <string>
#include <algorithm>
#include <cctype>

long long process_strings(long long iterations) {
    long long checksum = 0;
    for (long long i = 0; i < iterations; i++) {
        std::string raw = "   user_node_" + std::to_string(i) + "   ";
        size_t first = raw.find_first_not_of(' ');
        size_t last = raw.find_last_not_of(' ');
        std::string cleaned = raw.substr(first, (last - first + 1));
        std::transform(cleaned.begin(), cleaned.end(), cleaned.begin(), ::toupper);
        checksum += cleaned.length();
    }
    return checksum;
}

int main() {
    long long sum = process_strings(100000);
    std::cout << "Processed 100,000 strings, checksum = " << sum << "\n";
    return 0;
}
