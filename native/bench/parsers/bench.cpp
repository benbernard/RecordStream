#include "simdjson.h"
#include "yyjson.h"
#include <algorithm>
#include <array>
#include <chrono>
#include <fstream>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

size_t bytes;
std::string shape;
template<class F> void bench(const char *library, const char *op, F run) {
    using clock = std::chrono::steady_clock;
    const auto expected = run();
    std::array<double, 9> samples;
    for (double &s : samples) {
        auto start = clock::now();
        if (run() != expected) std::abort();
        s = std::chrono::duration<double>(clock::now()-start).count();
    }
    std::sort(samples.begin(),samples.end());
    std::cout << shape << ',' << library << ',' << op << ',' << bytes << ',' << expected
              << ',' << bytes / samples[4] / 1e6 << ',' << bytes / samples[8] / 1e6
              << ',' << bytes / samples[0] / 1e6 << '\n';
}

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    shape = argv[1];
    std::ifstream f(argv[2]);
    std::vector<simdjson::padded_string> data;
    for (std::string s; std::getline(f,s);) {
        bytes += s.size();
        data.emplace_back(s);
    }
    if (data.empty()) return 2;
    simdjson::dom::parser dom;
    simdjson::ondemand::parser lazy;
    bench("simdjson","parse",[&]{
        uint64_t total=0;
        for (auto &s : data) total+=dom.parse(s)["value"].get_uint64().value();
        return total;
    });
    bench("simdjson","project",[&]{
        uint64_t total=0;
        for (auto &s : data) {
            auto doc=lazy.iterate(s).value();
            total+=doc["value"].get_uint64().value();
        }
        return total;
    });
    // Retain one DOM document per line so formatting excludes parsing.
    std::vector<simdjson::dom::document> docs(data.size());
    for (size_t i=0;i<data.size();++i) {
        if (dom.parse_into_document(docs[i],data[i]).error()) return 3;
    }
    bench("simdjson","write",[&]{
        size_t total=0;
        for(auto &doc : docs) total+=simdjson::minify(doc.root()).size();
        return total;
    });
    std::vector<yyjson_doc*> yy;
    for(auto &s:data) {
        auto *doc=yyjson_read(s.data(),s.size(),0);
        if (!doc) return 4;
        yy.push_back(doc);
    }
    bench("yyjson","parse",[&]{
        uint64_t total=0;
        for(auto &s:data) {
            auto *doc=yyjson_read(s.data(),s.size(),0);
            total+=yyjson_get_uint(yyjson_obj_get(yyjson_doc_get_root(doc),"value"));
            yyjson_doc_free(doc);
        }
        return total;
    });
    bench("yyjson","write",[&]{
        size_t total=0;
        for(auto *doc:yy) {
            size_t len;
            auto *text=yyjson_write(doc,0,&len);
            if (!text) std::abort();
            total+=len;
            free(text);
        }
        return total;
    });
    for(auto *doc:yy) yyjson_doc_free(doc);
}
