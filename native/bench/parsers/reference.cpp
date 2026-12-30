// Linux simdjson DOM control for json_stream.py.
#include "simdjson.h"
#include <algorithm>
#include <chrono>
#include <ctime>
#include <iostream>
#include <string_view>
#include <vector>

int main() {
    std::ios::sync_with_stdio(false);
    simdjson::dom::parser parser;
    using clock = std::chrono::steady_clock;
    auto cpu = [] {
        timespec t;
        if (clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &t)) std::abort();
        return t.tv_sec * 1000000000LL + t.tv_nsec;
    };
    auto parse = [&](std::string_view line) {
        // A line can read ahead into the next line or the final SIMD padding.
        return parser.parse(line.data(), line.size(), false)["value"].get_uint64().value();
    };
    int64_t ns = 0, wall = 0;
    uint64_t rows = 0, sum = 0;
    std::string data;
    while (std::cin) {
        data.resize(32000000);
        std::cin.read(data.data(), data.size());
        data.resize(std::cin.gcount());
        if (data.empty()) break;
        if (data.back() != '\n') {
            std::string tail;
            std::getline(std::cin, tail);
            data += tail;
            data += '\n';
        }
        auto n = data.size();
        data.resize(n + simdjson::SIMDJSON_PADDING);
        std::vector<std::string_view> lines;
        std::string_view all(data.data(), n);
        while (!all.empty()) {
            auto end = all.find('\n');
            if (end) lines.emplace_back(all.substr(0, end));
            if (end == all.npos) break;
            all.remove_prefix(end + 1);
        }
        if (!rows)
            for (size_t i=0; i < std::min<size_t>(128, lines.size()); ++i) parse(lines[i]);
        rows += lines.size();
        auto start = clock::now();
        auto before = cpu();
        for (auto line : lines) sum += parse(line);
        ns += cpu() - before;
        wall += std::chrono::duration_cast<std::chrono::nanoseconds>(clock::now() - start).count();
    }
    if (!rows || std::cin.bad()) return 1;
    std::cout << ns << ' ' << wall << ' ' << rows << ' ' << sum << '\n';
}
