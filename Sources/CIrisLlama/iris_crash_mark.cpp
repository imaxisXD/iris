// See include/iris_crash_mark.h. What runs in a crash only opens a file named beforehand and writes
// ten bytes: nothing here allocates, locks or calls into Swift.

#include "iris_crash_mark.h"

#include <atomic>
#include <csignal>
#include <cstring>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#else
#include <fcntl.h>
#include <unistd.h>
#endif

namespace {

const char        kLine[] = "crashed=1\n";
constexpr size_t  kLineBytes = sizeof(kLine) - 1;
std::atomic<bool> g_armed{false};

#if defined(_WIN32)

wchar_t                      g_path[1024];
bool                         g_installed = false;
LPTOP_LEVEL_EXCEPTION_FILTER g_filter_before = nullptr;
void (*g_abort_before)(int) = SIG_DFL;

void mark() {
    if (!g_armed.exchange(false)) { return; }
    HANDLE h = CreateFileW(g_path, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                           nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (h == INVALID_HANDLE_VALUE) { return; }
    DWORD written = 0;
    (void) WriteFile(h, kLine, (DWORD) kLineBytes, &written, nullptr);
    CloseHandle(h);
}

LONG WINAPI on_fault(EXCEPTION_POINTERS * info) {
    // The model file is mapped: a drive pulled out shows up as this fault, and isn't the card's.
    if (!info || !info->ExceptionRecord || info->ExceptionRecord->ExceptionCode != EXCEPTION_IN_PAGE_ERROR) { mark(); }
    return g_filter_before ? g_filter_before(info) : EXCEPTION_CONTINUE_SEARCH;
}

// abort() ends the process itself once this returns. It never reaches the filter above.
void on_abort(int) { mark(); }

#else

char g_path[4096];
bool g_installed = false;
// Not SIGBUS: a page of the mapped model file that couldn't be read.
constexpr int    kSignals[] = {SIGABRT, SIGSEGV, SIGILL, SIGFPE, SIGTRAP};
struct sigaction g_before[sizeof(kSignals) / sizeof(kSignals[0])];

void on_signal(int sig) {
    if (g_armed.exchange(false)) {
        const int fd = open(g_path, O_WRONLY | O_APPEND);
        if (fd >= 0) {
            (void) !write(fd, kLine, kLineBytes);
            close(fd);
        }
    }
    // Back to what it did before; returning runs the fault (or the rest of abort()) again.
    for (size_t i = 0; i < sizeof(kSignals) / sizeof(kSignals[0]); i++) {
        if (kSignals[i] == sig) { sigaction(sig, &g_before[i], nullptr); }
    }
}

#endif

}  // namespace

void iris_crash_mark_arm(const char * path) {
    iris_crash_mark_disarm();
    if (!path || !*path) { return; }
#if defined(_WIN32)
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, g_path, 1024) == 0) { return; }
    g_filter_before = SetUnhandledExceptionFilter(on_fault);
    g_abort_before  = std::signal(SIGABRT, on_abort);
    if (g_abort_before == SIG_ERR) { g_abort_before = SIG_DFL; }
#else
    if (std::strlen(path) >= sizeof(g_path)) { return; }
    std::strcpy(g_path, path);
    struct sigaction sa;
    std::memset(&sa, 0, sizeof(sa));
    sa.sa_handler = on_signal;
    sigemptyset(&sa.sa_mask);
    for (size_t i = 0; i < sizeof(kSignals) / sizeof(kSignals[0]); i++) { sigaction(kSignals[i], &sa, &g_before[i]); }
#endif
    g_installed = true;
    g_armed.store(true);
}

void iris_crash_mark_disarm(void) {
    g_armed.store(false);
    if (!g_installed) { return; }
    g_installed = false;
#if defined(_WIN32)
    // A driver may have put its own on top meanwhile: that one stays. It may still hand on to ours,
    // which marks nothing any more and passes it along.
    const auto filter = SetUnhandledExceptionFilter(g_filter_before);
    if (filter != on_fault) { SetUnhandledExceptionFilter(filter); }
    const auto aborted = std::signal(SIGABRT, g_abort_before);
    if (aborted != on_abort && aborted != SIG_ERR) { std::signal(SIGABRT, aborted); }
#else
    for (size_t i = 0; i < sizeof(kSignals) / sizeof(kSignals[0]); i++) {
        struct sigaction now;
        if (sigaction(kSignals[i], nullptr, &now) == 0 && now.sa_handler == on_signal) {
            sigaction(kSignals[i], &g_before[i], nullptr);
        }
    }
#endif
}
