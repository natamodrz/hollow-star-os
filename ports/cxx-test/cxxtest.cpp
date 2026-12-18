// CxxTest: checks the C++ runtime of tools/delta-cxx (libc++, libc++abi, libunwind):
// exceptions, RTTI, thread_local, threads and std::filesystem. Prints "C++ OK" when all work.
// Part of Hollow Star OS, GPL-3.0-or-later.
#include <atomic>
#include <condition_variable>
#include <cstdio>
#include <filesystem>
#include <fstream>
#include <functional>
#include <memory>
#include <mutex>
#include <sstream>
#include <stdexcept>
#include <string>
#include <thread>
#include <typeinfo>
#include <vector>

namespace fs = std::filesystem;

static int failures = 0;

static void check(bool ok, const char* what)
{
    std::printf("C++ %s: %s\n", what, ok ? "ok" : "FAILED");
    if (!ok)
        failures++;
}

struct Shape {
    virtual ~Shape() = default;
    virtual int sides() const = 0;
};
struct Square : Shape {
    int sides() const override { return 4; }
};
struct Triangle : Shape {
    int sides() const override { return 3; }
};

struct Tracked {
    static int alive;
    Tracked() { alive++; }
    ~Tracked() { alive--; }
};
int Tracked::alive = 0;

static int deep(int n)
{
    Tracked guard;
    if (n == 0)
        throw std::runtime_error("deep end");
    return deep(n - 1) + 1;
}

static thread_local int per_thread = 7;

static void exceptions()
{
    std::string caught;
    try {
        deep(20);
    } catch (const std::exception& e) {
        caught = e.what();
    }
    check(caught == "deep end" && Tracked::alive == 0, "exceptions unwind through frames");

    int kind = 0;
    try {
        try {
            throw std::invalid_argument("x");
        } catch (const std::logic_error&) {
            kind = 1;
            throw;
        }
    } catch (const std::invalid_argument&) {
        kind = kind * 10 + 2;
    }
    check(kind == 12, "rethrow and base classes");

    bool any = false;
    try {
        std::function<void()> f = [] { throw 42; };
        f();
    } catch (...) {
        any = true;
    }
    check(any, "catch (...) through std::function");

    bool library = false;
    try {
        std::vector<int> v(2);
        (void)v.at(5);
    } catch (const std::out_of_range&) {
        library = true;
    }
    check(library, "exceptions from libc++");
}

static void rtti()
{
    std::unique_ptr<Shape> a(new Square), b(new Triangle);
    check(dynamic_cast<Square*>(a.get()) != nullptr && dynamic_cast<Square*>(b.get()) == nullptr &&
              typeid(*b) == typeid(Triangle) && a->sides() + b->sides() == 7,
          "dynamic_cast and typeid");
    bool bad = false;
    try {
        Shape& s = *b;
        (void)dynamic_cast<Square&>(s);
    } catch (const std::bad_cast&) {
        bad = true;
    }
    check(bad, "std::bad_cast");
}

static void threads()
{
    std::mutex lock;
    std::condition_variable ready;
    std::atomic<int> sum{0};
    int done = 0;
    std::vector<std::thread> workers;
    for (int i = 0; i < 4; i++) {
        workers.emplace_back([&, i] {
            per_thread += i;
            sum += per_thread;
            std::lock_guard<std::mutex> hold(lock);
            done++;
            ready.notify_one();
        });
    }
    {
        std::unique_lock<std::mutex> hold(lock);
        ready.wait(hold, [&] { return done == 4; });
    }
    for (auto& w : workers)
        w.join();
    // Each thread starts from its own copy of 7: 7+8+9+10.
    check(sum == 34 && per_thread == 7, "threads, condition_variable and thread_local");
    std::printf("C++ hardware_concurrency: %u\n", std::thread::hardware_concurrency());
}

static void filesystem()
{
    std::error_code error;
    const fs::path root = "/user/cxxtest";
    fs::remove_all(root, error);
    fs::create_directories(root / "a" / "b");
    {
        std::ofstream out(root / "a" / "note.txt");
        out << "twelve bytes";
    }
    int entries = 0;
    for (const auto& entry : fs::recursive_directory_iterator(root)) {
        (void)entry;
        entries++;
    }
    const bool sized = fs::file_size(root / "a" / "note.txt") == 12;
    fs::rename(root / "a" / "note.txt", root / "note2.txt");
    std::ifstream in(root / "note2.txt");
    std::string text;
    std::getline(in, text);
    bool thrown = false;
    try {
        (void)fs::file_size(root / "missing");
    } catch (const fs::filesystem_error&) {
        thrown = true;
    }
    const auto removed = fs::remove_all(root);
    check(entries == 3 && sized && text == "twelve bytes" && thrown && removed == 4 &&
              !fs::exists(root),
          "std::filesystem");
}

// More threads than may run at once, one after another, each with a large buffer on its stack.
static void many_threads()
{
    int good = 0;
    for (int i = 0; i < 100; i++) {
        std::thread([&good, i] {
            volatile char buffer[128 * 1024];
            for (std::size_t at = 0; at < sizeof buffer; at += 1024)
                buffer[at] = static_cast<char>(i);
            good += buffer[sizeof buffer - 1024] == static_cast<char>(i);
        }).join();
    }
    check(good == 100, "100 threads with large stacks");
}

// fread, fgetc, ungetc and fseek on one file.
static void stdio()
{
    const char* path = "/user/cxxtest.txt";
    std::FILE* file = std::fopen(path, "wb");
    bool good = file && std::fwrite("abcdefgh", 1, 8, file) == 8;
    if (file)
        std::fclose(file);
    file = std::fopen(path, "rb");
    char text[9] = {};
    good = good && file && std::fread(text, 1, 1, file) == 1 && text[0] == 'a' &&
           std::fgetc(file) == 'b' && std::ungetc('B', file) == 'B' &&
           std::fread(text, 1, 3, file) == 3 && std::string(text) == "Bcd" && !std::feof(file) &&
           std::fread(text, 1, 8, file) == 4 && std::feof(file) &&
           std::fseek(file, 7, SEEK_SET) == 0 && std::fgetc(file) == 'h';
    if (file)
        std::fclose(file);
    std::remove(path);
    check(good, "fread, fgetc and ungetc");
}

int main()
{
    exceptions();
    rtti();
    threads();
    many_threads();
    stdio();
    filesystem();
    std::ostringstream summary;
    summary << (failures == 0 ? "C++ OK" : "C++ FAILED");
    std::puts(summary.str().c_str());
    return failures == 0 ? 0 : 1;
}
