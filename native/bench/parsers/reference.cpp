// Linux simdjson DOM control for json_stream.py.
#include "simdjson.h"
#include <algorithm>
#include <chrono>
#include <ctime>
#include <iostream>
#include <string_view>
#include <vector>

int main(int argc, char **argv) {
    if (argc != 5) return 1;
    auto data = simdjson::padded_string::load(argv[2]).value();
    auto runs = std::stoul(argv[3]), copies = std::stoul(argv[4]);
    std::vector<std::string_view> lines;
    std::string_view all(data.data(), data.size());
    while (!all.empty()) {
        auto end = all.find('\n');
        if (end) lines.emplace_back(all.substr(0, end));
        if (end == all.npos) break;
        all.remove_prefix(end + 1);
    }
    if (lines.empty()) return 2;
    simdjson::dom::parser parser;
    auto parse = [&](std::string_view line) {
        // A line can read ahead into the next line or the final SIMD padding.
        return parser.parse(line.data(), line.size(), false)["value"].get_uint64().value();
    };
    for (size_t i=0; i < std::min<size_t>(128, lines.size()); ++i) parse(lines[i]);
    using clock = std::chrono::steady_clock;
    auto cpu = [] {
        timespec t;
        if (clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &t)) std::abort();
        return t.tv_sec * 1000000000LL + t.tv_nsec;
    };
    for (size_t r=0; r < runs; ++r) {
        auto start = clock::now();
        auto before = cpu();
        uint64_t sum = 0;
        for (size_t n=0; n < copies; ++n)
            for (auto line : lines) sum += parse(line);
        auto ns = cpu() - before;
        auto wall = std::chrono::duration_cast<std::chrono::nanoseconds>(clock::now() - start);
        std::cout << ns << ' ' << wall.count() << ' ' << lines.size() * copies << ' ' << sum << '\n';
    }
}
