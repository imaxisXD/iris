// iris_llama.cpp: the one C++ file behind iris_llama.h (pure C99). Compiled into the brain.
//
// With IRIS_HAVE_LLAMA it drives llama.cpp b12110 (scripts/llama/PIN) through llama.h's C API
// only, compiled against the pinned headers in llama-include/. Without it, every backend, model
// and session function returns IRIS_E_UNAVAILABLE; logging, SHA-256 and cancel tokens still work.
//
// Rules kept throughout (see iris_llama.h):
// - No exception escapes an extern "C" function; errors become a status and a sanitised sentence
//   in a thread-local (never prompt text, never paths).
// - Nothing that can reach a GGML_ASSERT (which aborts the process) is called with arguments the
//   shim hasn't validated: token ids, outputs per decode, n_ubatch vs n_rs_seq, logits rows.
// - The CPU backend's own functions (ggml-cpu.h: thread pools, features) are reached only through
//   ggml_backend_reg_get_proc_address: in a GGML_BACKEND_DL build they live in the variant
//   library, so the exe may link only llama, ggml and ggml-base.
// - On Windows no llama/ggml import is touched before iris_backend_init has loaded the DLLs by
//   absolute path (they may be delay-loaded).

#if defined(_WIN32) && defined(__clang__) && !defined(_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH)
// Swift 6.3.3 ships Clang 21 while VS 2026 (MSVC 14.52) STL headers gate on Clang 22 (STL1000).
#  define _ALLOW_COMPILER_AND_STL_VERSION_MISMATCH
#endif

#include "iris_llama.h"

#include <algorithm>
#include <atomic>
#include <cctype>
#include <cerrno>
#include <chrono>
#include <climits>
#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <mutex>
#include <new>
#include <string>
#include <thread>
#include <vector>

// ---------------------------------------------------------------------------------------------
// Shared by both build modes: errors, SHA-256, logging configuration, cancel tokens.
// ---------------------------------------------------------------------------------------------

struct iris_cancel {
    std::atomic<bool> fired{false};
};

namespace {

thread_local std::string t_last_error;

void set_error(const char * fmt, ...)
#if defined(__GNUC__) || defined(__clang__)
    __attribute__((format(printf, 1, 2)))
#endif
    ;

void set_error(const char * fmt, ...) {
    char buf[320];
    va_list ap;
    va_start(ap, fmt);
    const int n = std::vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    try {
        t_last_error.assign(buf, n < 0 ? 0 : std::min<size_t>((size_t) n, sizeof(buf) - 1));
    } catch (...) {
        // Out of memory while reporting an error: keep the previous message.
    }
}

[[maybe_unused]] void clear_error() { t_last_error.clear(); }

// ---- SHA-256, FIPS 180-4 ----------------------------------------------------------------------

struct Sha256 {
    uint32_t h[8];
    uint64_t total = 0;
    uint8_t  block[64];
    size_t   used = 0;

    Sha256() {
        static const uint32_t init[8] = {0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au,
                                         0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u};
        std::memcpy(h, init, sizeof(h));
    }

    static uint32_t rotr(uint32_t x, int n) { return (x >> n) | (x << (32 - n)); }

    void compress(const uint8_t * p) {
        static const uint32_t k[64] = {
            0x428a2f98u, 0x71374491u, 0xb5c0fbcfu, 0xe9b5dba5u, 0x3956c25bu, 0x59f111f1u, 0x923f82a4u, 0xab1c5ed5u,
            0xd807aa98u, 0x12835b01u, 0x243185beu, 0x550c7dc3u, 0x72be5d74u, 0x80deb1feu, 0x9bdc06a7u, 0xc19bf174u,
            0xe49b69c1u, 0xefbe4786u, 0x0fc19dc6u, 0x240ca1ccu, 0x2de92c6fu, 0x4a7484aau, 0x5cb0a9dcu, 0x76f988dau,
            0x983e5152u, 0xa831c66du, 0xb00327c8u, 0xbf597fc7u, 0xc6e00bf3u, 0xd5a79147u, 0x06ca6351u, 0x14292967u,
            0x27b70a85u, 0x2e1b2138u, 0x4d2c6dfcu, 0x53380d13u, 0x650a7354u, 0x766a0abbu, 0x81c2c92eu, 0x92722c85u,
            0xa2bfe8a1u, 0xa81a664bu, 0xc24b8b70u, 0xc76c51a3u, 0xd192e819u, 0xd6990624u, 0xf40e3585u, 0x106aa070u,
            0x19a4c116u, 0x1e376c08u, 0x2748774cu, 0x34b0bcb5u, 0x391c0cb3u, 0x4ed8aa4au, 0x5b9cca4fu, 0x682e6ff3u,
            0x748f82eeu, 0x78a5636fu, 0x84c87814u, 0x8cc70208u, 0x90befffau, 0xa4506cebu, 0xbef9a3f7u, 0xc67178f2u};
        uint32_t w[64];
        for (int i = 0; i < 16; i++) {
            w[i] = (uint32_t) p[4 * i] << 24 | (uint32_t) p[4 * i + 1] << 16 | (uint32_t) p[4 * i + 2] << 8 |
                   (uint32_t) p[4 * i + 3];
        }
        for (int i = 16; i < 64; i++) {
            const uint32_t s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >> 3);
            const uint32_t s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16] + s0 + w[i - 7] + s1;
        }
        uint32_t a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7];
        for (int i = 0; i < 64; i++) {
            const uint32_t S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
            const uint32_t ch = (e & f) ^ (~e & g);
            const uint32_t t1 = hh + S1 + ch + k[i] + w[i];
            const uint32_t S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
            const uint32_t mj = (a & b) ^ (a & c) ^ (b & c);
            const uint32_t t2 = S0 + mj;
            hh = g; g = f; f = e; e = d + t1; d = c; c = b; b = a; a = t1 + t2;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
    }

    void update(const uint8_t * p, size_t n) {
        total += n;
        while (n > 0) {
            const size_t take = std::min(n, sizeof(block) - used);
            std::memcpy(block + used, p, take);
            used += take; p += take; n -= take;
            if (used == sizeof(block)) { compress(block); used = 0; }
        }
    }

    void finish(uint8_t out[32]) {
        const uint64_t bits = total * 8;
        const uint8_t one = 0x80, zero = 0;
        update(&one, 1);
        while (used != 56) { update(&zero, 1); }
        uint8_t len[8];
        for (int i = 0; i < 8; i++) { len[i] = (uint8_t) (bits >> (56 - 8 * i)); }
        update(len, 8);
        for (int i = 0; i < 8; i++) {
            out[4 * i]     = (uint8_t) (h[i] >> 24);
            out[4 * i + 1] = (uint8_t) (h[i] >> 16);
            out[4 * i + 2] = (uint8_t) (h[i] >> 8);
            out[4 * i + 3] = (uint8_t) h[i];
        }
    }
};

// ---- logging configuration --------------------------------------------------------------------
// The hook can change from any thread while ggml's compute threads log, so the three values are
// read together under a mutex and the hook is called outside it.

std::mutex  g_log_mu;
iris_log_fn g_log_fn   = nullptr;
void *      g_log_user = nullptr;
int32_t     g_log_min  = IRIS_LOG_WARN;
// What this thread has to say right now is only worth a line from here on.
thread_local int32_t t_log_min = IRIS_LOG_DEBUG;

void emit_log(int32_t level, const char * msg) {
    if (level < t_log_min) { return; }
    iris_log_fn fn;
    void *      user;
    int32_t     min;
    {
        std::lock_guard<std::mutex> lock(g_log_mu);
        fn = g_log_fn; user = g_log_user; min = g_log_min;
    }
    if (fn && msg && level >= min) { fn(level, msg, user); }
}

[[maybe_unused]] void emit_logf(int32_t level, const char * fmt, ...)
#if defined(__GNUC__) || defined(__clang__)
    __attribute__((format(printf, 2, 3)))
#endif
    ;

[[maybe_unused]] void emit_logf(int32_t level, const char * fmt, ...) {
    char buf[512];
    va_list ap;
    va_start(ap, fmt);
    std::vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    emit_log(level, buf);
}

} // namespace

extern "C" {

uint32_t iris_abi_version(void) { return IRIS_LLAMA_ABI; }

const char * iris_last_error(void) { return t_last_error.c_str(); }

int32_t iris_has_llama(void) {
#if IRIS_HAVE_LLAMA
    return 1;
#else
    return 0;
#endif
}

void iris_sha256(const void * data, size_t n, uint8_t out[32]) {
    if (!out) { return; }
    Sha256 s;
    if (data && n > 0) { s.update(static_cast<const uint8_t *>(data), n); }
    s.finish(out);
}

void iris_set_log(iris_log_fn fn, void * user, int32_t min_level) {
    std::lock_guard<std::mutex> lock(g_log_mu);
    g_log_fn   = fn;
    g_log_user = user;
    g_log_min  = std::max<int32_t>(IRIS_LOG_DEBUG, std::min<int32_t>(min_level, IRIS_LOG_ERROR));
}

iris_cancel * iris_cancel_new(void) { return new (std::nothrow) iris_cancel(); }

void iris_cancel_fire(iris_cancel * c) {
    if (c) { c->fired.store(true, std::memory_order_release); }
}

bool iris_cancel_fired(const iris_cancel * c) {
    return c != nullptr && c->fired.load(std::memory_order_acquire);
}

void iris_cancel_free(iris_cancel * c) { delete c; }

} // extern "C"

#if IRIS_HAVE_LLAMA
// ---------------------------------------------------------------------------------------------
// The real engine: llama.cpp b12110.
// ---------------------------------------------------------------------------------------------

#include "llama.h"
#include "ggml-backend.h"

#if defined(_WIN32)
#  ifndef WIN32_LEAN_AND_MEAN
#    define WIN32_LEAN_AND_MEAN
#  endif
#  ifndef NOMINMAX
#    define NOMINMAX
#  endif
#  include <stdlib.h>
#  include <windows.h>
#  if defined(_M_X64) || defined(__x86_64__)
#    include <intrin.h>
#  endif
#  if defined(IRIS_GGML_DELAYLOAD)
#    include <delayimp.h>
#  endif
#else
#  include <dirent.h>
#  include <dlfcn.h>
#  include <unistd.h>
#  if defined(__APPLE__)
#    include <sys/sysctl.h>
#  endif
#endif

#if (defined(__x86_64__) || defined(_M_X64)) && (defined(__clang__) || defined(__GNUC__))
#  include <immintrin.h>
#elif defined(__aarch64__) || defined(_M_ARM64)
#  include <arm_neon.h>
#endif

static_assert(sizeof(iris_token) == sizeof(llama_token), "iris_token must match llama_token");

struct iris_model {
    llama_model *       model      = nullptr;
    const llama_vocab * vocab      = nullptr;
    int32_t             n_vocab    = 0;
    bool                vocab_only = false;
    bool                using_gpu  = false;
    llama_adapter_lora * addon     = nullptr;   // freed by llama.cpp with the model
    bool                had_session = false;
    iris_model_info     info{};
};

struct iris_session {
    iris_model *        model = nullptr;
    llama_context *     ctx   = nullptr;
    llama_memory_t      mem   = nullptr;
    const llama_vocab * vocab = nullptr;
    int32_t             n_vocab = 0;

    uint32_t n_ctx = 0, n_ubatch = 0, n_outputs_max = 0, n_rs_seq = 0, n_prefix_slots = 0;
    int32_t  rollback = IRIS_ROLLBACK_UNSUPPORTED;

    ggml_threadpool_t tp       = nullptr;
    ggml_threadpool_t tp_batch = nullptr;   // == tp when the counts match
    int32_t           n_threads = 0;
    int32_t           n_threads_batch = 0;
    int32_t           small_verify_tp_max = 0;

    llama_batch batch{};
    bool        batch_ok = false;

    int32_t n_past = 0;
    bool    dirty  = false;

    bool                       addon_on      = false;   // asked for: iris_session_use_addon
    bool                       addon_applied = false;   // what the context was last given (`decode`)
    std::vector<bool>          slot_addon;              // per prefix slot (0 unused): read with it

    std::atomic<bool>          shutdown{false};
    std::atomic<iris_cancel *> active{nullptr};

    enum BackendSamplerMode {
        kBackendNone   = 0,
        kBackendGreedy = 1,
        kBackendTopK   = 2,
    };

    // sampling
    float                         temperature              = 0.0f;
    bool                          has_positive_bias        = false;
    std::vector<llama_logit_bias> biases;      // merged, sorted by token, in range, finite, != 0
    std::vector<llama_token>      suppress;    // GGUF tokenizer.ggml.suppress_tokens (-inf)
    llama_sampler *               chain                    = nullptr;   // temperature > 0 only
    // Patterns, never given to the context themselves: `install_backend_sampler` gives it a copy.
    llama_sampler *               backend_greedy           = nullptr;   // GPU argmax chain (temp == 0, unbiased)
    llama_sampler *               backend_topk             = nullptr;   // GPU top-K chain (temp == 0, <=16 neg biases)
    llama_sampler *               backend_installed        = nullptr;   // the copy the context uses now
    std::vector<llama_sampler *>  backend_retired;                      // replaced since the last good decode
    bool                          backend_greedy_supported = false;
    bool                          backend_topk_supported   = false;
    BackendSamplerMode            backend_mode             = kBackendNone;
    bool                          on_device_ckpt           = false;     // GPU-resident verify checkpoints

    std::vector<float>   row;                  // scratch: one biased logits row
    std::vector<uint8_t> ckpt;                 // PARTIAL_ONLY checkpoint for verify
    bool                 keep_logits = false;
    std::vector<float>   kept;                 // kept_rows x n_vocab biased rows
    int32_t              kept_rows = 0;
};

namespace {

// ggml's backend interface version at b12110 (ggml/src/ggml-backend-impl.h, GGML_BACKEND_API_VERSION;
// struct ggml_backend_reg begins with `int api_version`). Checked before registering a variant we
// loaded ourselves, as ggml_backend_load would. Re-check when the pin moves.
[[maybe_unused]] constexpr int kGgmlBackendApiVersion = 3;

std::mutex          g_backend_mu;
std::atomic<bool>   g_backend_ready{false};
std::string         g_backend_desc;
ggml_backend_dev_t  g_gpu_dev = nullptr;
iris_gpu_info       g_gpu_info{};

using threadpool_new_fn  = ggml_threadpool_t (*)(struct ggml_threadpool_params *);
using threadpool_free_fn = void (*)(ggml_threadpool_t);
threadpool_new_fn  g_tp_new  = nullptr;
threadpool_free_fn g_tp_free = nullptr;

// ---- llama.cpp / ggml log and abort hooks ----

void log_trampoline(enum ggml_log_level level, const char * text, void *) {
    static thread_local int32_t last = IRIS_LOG_INFO;
    int32_t lv;
    switch (level) {
        case GGML_LOG_LEVEL_DEBUG: lv = IRIS_LOG_DEBUG; break;
        case GGML_LOG_LEVEL_INFO:  lv = IRIS_LOG_INFO;  break;
        case GGML_LOG_LEVEL_WARN:  lv = IRIS_LOG_WARN;  break;
        case GGML_LOG_LEVEL_ERROR: lv = IRIS_LOG_ERROR; break;
        case GGML_LOG_LEVEL_CONT:  lv = last;           break;
        default:                   lv = IRIS_LOG_INFO;  break;
    }
    if (level != GGML_LOG_LEVEL_CONT) { last = lv; }
    emit_log(lv, text);
}

// "<folders>/ggml-vulkan.cpp:6293: GGML_ASSERT(...) failed" from its file name on. The folders are
// the build machine's; with them in, the log's path filter (`LlamaBackend.redactPaths`) took the
// whole line, and a crash report said nothing about what had failed.
const char * without_folders(const char * message) {
    const char * name = message;
    for (const char * p = message; *p && *p != '\n'; p++) {
        if (*p == '/' || *p == '\\') { name = p + 1; }
        if (*p == ':' && p[1] >= '0' && p[1] <= '9') { return name; }
    }
    return message;
}

void abort_trampoline(const char * message) {
    char buf[1024];
    std::snprintf(buf, sizeof(buf), "ggml abort: %s\n", message ? without_folders(message) : "");
    emit_log(IRIS_LOG_ERROR, buf);
}

// ---- small helpers ----

bool valid_variant_name(const char * v) {
    if (!v || !*v) { return false; }
    for (const char * p = v; *p; ++p) {
        const unsigned char c = (unsigned char) *p;
        if (!(std::isalnum(c) || c == '_')) { return false; }
    }
    return std::strlen(v) < 64;
}

[[maybe_unused]] bool iequals(const std::string & a, const std::string & b) {
    if (a.size() != b.size()) { return false; }
    for (size_t i = 0; i < a.size(); i++) {
        if (std::tolower((unsigned char) a[i]) != std::tolower((unsigned char) b[i])) { return false; }
    }
    return true;
}

[[maybe_unused]] bool istarts_with(const std::string & s, const std::string & p) {
    return s.size() >= p.size() && iequals(s.substr(0, p.size()), p);
}

[[maybe_unused]] bool iends_with(const std::string & s, const std::string & p) {
    return s.size() >= p.size() && iequals(s.substr(s.size() - p.size()), p);
}

[[maybe_unused]] bool icontains(const std::string & hay, const char * needle) {
    if (!needle || !*needle) { return true; }
    const size_t nlen = std::strlen(needle);
    if (hay.size() < nlen) { return false; }
    for (size_t i = 0; i + nlen <= hay.size(); i++) {
        bool match = true;
        for (size_t j = 0; j < nlen; j++) {
            if (std::tolower((unsigned char) hay[i + j]) != std::tolower((unsigned char) needle[j])) {
                match = false;
                break;
            }
        }
        if (match) { return true; }
    }
    return false;
}

[[maybe_unused]] bool is_software_gpu_desc(const char * desc) {
    if (!desc || !*desc) { return false; }
    const std::string s(desc);
    return icontains(s, "llvmpipe") || icontains(s, "swiftshader") ||
           icontains(s, "microsoft basic render") || icontains(s, "lavapipe") ||
           icontains(s, "warp") || icontains(s, "software");
}

void copy_out(const std::string & s, char * dst, size_t cap) {
    if (!dst || cap == 0) { return; }
    const size_t n = std::min(s.size(), cap - 1);
    std::memcpy(dst, s.data(), n);
    dst[n] = '\0';
}

std::string features_of(ggml_backend_reg_t reg) {
    std::string out;
    if (!reg) { return out; }
    auto fn = (ggml_backend_get_features_t) ggml_backend_reg_get_proc_address(reg, "ggml_backend_get_features");
    if (!fn) { return out; }
    for (const ggml_backend_feature * f = fn(reg); f && f->name; ++f) {
        if (!out.empty()) { out += ' '; }
        out += f->name;
        if (f->value && std::strcmp(f->value, "1") != 0) { out += '='; out += f->value; }
    }
    return out;
}

struct CpuTopology {
    int  physical_total   = 4;
    int  perf_cores       = 4;
    bool hybrid           = false;
    bool has_pcore_mask   = false;
    bool pcore_cpumask[GGML_MAX_N_THREADS]   = {};
    bool has_hybrid4_mask = false;
    int  hybrid4_threads  = 0;
    bool hybrid4_cpumask[GGML_MAX_N_THREADS] = {};
};

CpuTopology detect_cpu_topology() {
    CpuTopology topo{};
#if defined(_WIN32)
    DWORD len = 0;
    GetLogicalProcessorInformationEx(RelationProcessorCore, nullptr, &len);
    if (len > 0) {
        std::vector<uint8_t> buf(len);
        if (GetLogicalProcessorInformationEx(RelationProcessorCore,
                (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX) buf.data(), &len)) {
            struct CoreRec {
                uint8_t   eff;
                uint16_t  group;
                uintptr_t mask;
                bool      has_group;
            };
            std::vector<CoreRec> cores;
            uint8_t max_eff = 0;
            uint8_t min_eff = 255;
            for (DWORD off = 0; off < len;) {
                auto * info = (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX) (buf.data() + off);
                if (info->Relationship == RelationProcessorCore) {
                    const uint8_t eff = info->Processor.EfficiencyClass;
                    if (eff > max_eff) { max_eff = eff; }
                    if (eff < min_eff) { min_eff = eff; }
                    CoreRec rec{eff, 0, 0, false};
                    if (info->Processor.GroupCount > 0) {
                        rec.group = info->Processor.GroupMask[0].Group;
                        rec.mask  = (uintptr_t) info->Processor.GroupMask[0].Mask;
                        rec.has_group = true;
                    }
                    cores.push_back(rec);
                }
                if (info->Size == 0) { break; }
                off += info->Size;
            }
            if (!cores.empty()) {
                topo.physical_total = (int) cores.size();
                int perf = 0;
                int mask_bits = 0;
                bool all_group0 = true;
                auto first_bit = [](const CoreRec & c) -> int {
                    if (!c.has_group || c.group != 0 || c.mask == 0) { return -1; }
                    int bit = 0;
                    uintptr_t m = c.mask;
                    while ((m & 1u) == 0u && bit < 64) { m >>= 1; bit++; }
                    return bit < GGML_MAX_N_THREADS ? bit : -1;
                };
                for (const CoreRec & c : cores) {
                    if (c.eff == max_eff) {
                        perf++;
                        const int bit = first_bit(c);
                        if (bit < 0) {
                            all_group0 = false;
                        } else {
                            topo.pcore_cpumask[bit] = true;
                            mask_bits++;
                        }
                    }
                }
                topo.perf_cores     = perf > 0 ? perf : topo.physical_total;
                topo.hybrid         = max_eff > min_eff && topo.perf_cores > 0 && topo.perf_cores < topo.physical_total;
                topo.has_pcore_mask = topo.hybrid && all_group0 && mask_bits == topo.perf_cores;
                // On 2P+E laptops (1-3 P-cores), pin decode threads to ALL P-cores plus the highest-
                // efficiency E-cores so Windows never migrates decode entirely onto E/LP-E cores.
                if (topo.hybrid && topo.has_pcore_mask && topo.perf_cores < 4) {
                    const int target = std::min(topo.physical_total, std::max(4, topo.perf_cores * 2));
                    std::memcpy(topo.hybrid4_cpumask, topo.pcore_cpumask, sizeof(topo.hybrid4_cpumask));
                    int picked = topo.perf_cores;
                    std::vector<CoreRec> e_cores;
                    for (const CoreRec & c : cores) {
                        if (c.eff < max_eff) { e_cores.push_back(c); }
                    }
                    std::stable_sort(e_cores.begin(), e_cores.end(),
                                     [](const CoreRec & a, const CoreRec & b) { return a.eff > b.eff; });
                    for (const CoreRec & c : e_cores) {
                        if (picked >= target) { break; }
                        const int bit = first_bit(c);
                        if (bit >= 0 && !topo.hybrid4_cpumask[bit]) {
                            topo.hybrid4_cpumask[bit] = true;
                            picked++;
                        }
                    }
                    if (picked == target) {
                        topo.has_hybrid4_mask = true;
                        topo.hybrid4_threads  = picked;
                    }
                }
                return topo;
            }
        }
    }
#elif defined(__APPLE__)
    int total = 0;
    size_t len = sizeof(total);
    const bool have_total = sysctlbyname("hw.physicalcpu", &total, &len, nullptr, 0) == 0 && total > 0;
    int perf = 0;
    len = sizeof(perf);
    const bool have_perf = sysctlbyname("hw.perflevel0.physicalcpu", &perf, &len, nullptr, 0) == 0 && perf > 0;
    if (have_total || have_perf) {
        topo.physical_total = have_total ? total : perf;
        topo.perf_cores     = have_perf ? std::min(perf, topo.physical_total) : topo.physical_total;
        topo.hybrid         = topo.perf_cores > 0 && topo.perf_cores < topo.physical_total;
        return topo;
    }
#else
    // Linux: distinct thread-sibling sets are physical cores.
    std::vector<std::string> seen;
    for (int cpu = 0; cpu < 4096; cpu++) {
        char path[128];
        std::snprintf(path, sizeof(path), "/sys/devices/system/cpu/cpu%d/topology/thread_siblings", cpu);
        FILE * f = std::fopen(path, "r");
        if (!f) { break; }
        char line[256] = {0};
        const bool ok = std::fgets(line, sizeof(line), f) != nullptr;
        std::fclose(f);
        if (ok && std::find(seen.begin(), seen.end(), std::string(line)) == seen.end()) { seen.emplace_back(line); }
    }
    if (!seen.empty()) {
        topo.physical_total = (int) seen.size();
        topo.perf_cores     = topo.physical_total;
        return topo;
    }
#endif
    const unsigned hc = std::thread::hardware_concurrency();
    const int n = hc == 0 ? 4 : (hc <= 4 ? (int) hc : (int) hc / 2);
    topo.physical_total = n;
    topo.perf_cores     = n;
    return topo;
}

// An environment variable, "" when unset. (MSVC's CRT deprecates getenv.)
std::string env_string(const char * name) {
#if defined(_WIN32)
    char * v = nullptr;
    size_t n = 0;
    if (_dupenv_s(&v, &n, name) != 0 || v == nullptr) { return std::string(); }
    std::string out(v);
    std::free(v);
    return out;
#else
    const char * v = std::getenv(name);
    return v ? std::string(v) : std::string();
#endif
}

int env_threads() {
    const std::string s = env_string("IRIS_LLAMA_THREADS");
    if (s.empty()) { return 0; }
    const char * v = s.c_str();
    char * end = nullptr;
    errno = 0;
    const long n = std::strtol(v, &end, 10);
    if (errno != 0 || end == v || *end != '\0' || n < 1 || n > 512) { return 0; }
    return (int) n;
}

[[maybe_unused]] bool env_gpu_disabled() {
    const std::string s = env_string("IRIS_LLAMA_GPU");
    if (s.empty()) { return false; }
    return iequals(s, "0") || iequals(s, "off") || iequals(s, "cpu") ||
           iequals(s, "none") || iequals(s, "false");
}

bool env_backend_sampling_enabled() {
    const std::string s = env_string("IRIS_LLAMA_BACKEND_SAMPLING");
    if (s.empty()) { return true; }
    return !(iequals(s, "0") || iequals(s, "off") || iequals(s, "false") || iequals(s, "no"));
}

// Whether sessions on this model pick tokens inside the graph. Only worth it on a GPU; the test
// knob IRIS_LLAMA_BACKEND_SAMPLING=force does it on the processor too, so a computer with no
// graphics card (CI, the box, a VM) runs the same installing and swapping of pickers. Like a real
// card, IRIS_LLAMA_GPU=off (what Iris starts the helper with after two stops) rules it out.
bool wants_backend_sampling(const iris_model * m) {
    if (!env_backend_sampling_enabled()) { return false; }
    return m->using_gpu ||
           (iequals(env_string("IRIS_LLAMA_BACKEND_SAMPLING"), "force") && !env_gpu_disabled());
}

#if defined(_WIN32)
void set_env_if_unset(const wchar_t * name, const wchar_t * value) {
    if (!name || !value) { return; }
    if (GetEnvironmentVariableW(name, nullptr, 0) == 0 && GetLastError() == ERROR_ENVVAR_NOT_FOUND) {
        SetEnvironmentVariableW(name, value);
        (void) _wputenv_s(name, value);
    }
}
#endif

// Non-negative device index when IRIS_LLAMA_GPU="vulkan:<n>" or "dev<n>" pins a specific GPU.
// Plain "1", "on", "true", "vulkan" mean "enable best hardware GPU" (not device index 1).
[[maybe_unused]] int env_gpu_forced_index() {
    std::string s = env_string("IRIS_LLAMA_GPU");
    if (s.empty()) { return -1; }
    if (istarts_with(s, "vulkan:")) { s = s.substr(7); }
    else if (istarts_with(s, "dev")) { s = s.substr(3); }
    else { return -1; }
    if (s.empty()) { return -1; }
    const char * v = s.c_str();
    char * end = nullptr;
    errno = 0;
    const long n = std::strtol(v, &end, 10);
    if (errno != 0 || end == v || *end != '\0' || n < 0 || n > 63) { return -1; }
    return (int) n;
}

// ---- loading the CPU variant (GGML_BACKEND_DL builds) ----

#if defined(IRIS_GGML_DL)

#if defined(_WIN32)
const char * const kVariantPrefix = "ggml-cpu";
const char * const kVariantSuffix = ".dll";
const char * const kVulkanLib     = "ggml-vulkan.dll";

std::wstring widen(const std::string & s, bool * ok) {
    *ok = true;
    if (s.empty()) { return std::wstring(); }
    const int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), (int) s.size(), nullptr, 0);
    if (n <= 0) { *ok = false; return std::wstring(); }
    std::wstring w((size_t) n, L'\0');
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), (int) s.size(), &w[0], n);
    return w;
}

std::string narrow(const wchar_t * w) {
    const int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, nullptr, 0, nullptr, nullptr);
    if (n <= 1) { return std::string(); }
    std::string s((size_t) n - 1, '\0');
    WideCharToMultiByte(CP_UTF8, 0, w, -1, &s[0], n, nullptr, nullptr);
    return s;
}

struct LibDir {
    std::wstring wdir;   // absolute, backslashes, no trailing separator
};

bool open_dir(const char * dir, LibDir * out) {
    if (!dir) { set_error("iris_backend_init: no library folder given"); return false; }
    std::string d(dir);
    std::replace(d.begin(), d.end(), '/', '\\');
    while (d.size() > 3 && d.back() == '\\') { d.pop_back(); }
    const bool drive = d.size() >= 3 && std::isalpha((unsigned char) d[0]) && d[1] == ':' && d[2] == '\\';
    const bool unc   = d.size() >= 3 && d[0] == '\\' && d[1] == '\\';
    if (!drive && !unc) { set_error("iris_backend_init: the library folder must be an absolute path"); return false; }
    if (d.back() == '\\') { d.pop_back(); }   // "C:\" -> "C:"; files are joined with "\"
    bool ok = false;
    out->wdir = widen(d, &ok);
    if (!ok) { set_error("iris_backend_init: the library folder isn't valid UTF-8"); return false; }
    return true;
}

// Loads `file` from the folder by absolute path; its own imports resolve from that folder, then
// System32 (never the current directory or PATH). No error dialog.
void * lib_open(const LibDir & dir, const std::string & file, unsigned long * err) {
    bool ok = false;
    const std::wstring path = dir.wdir + L"\\" + widen(file, &ok);
    DWORD old_mode = 0;
    SetThreadErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX, &old_mode);
    HMODULE h = LoadLibraryExW(path.c_str(), nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    const DWORD e = h ? 0 : GetLastError();
    SetThreadErrorMode(old_mode, nullptr);
    if (err) { *err = e; }
    return (void *) h;
}

bool lib_exists(const LibDir & dir, const std::string & file) {
    bool ok = false;
    const std::wstring path = dir.wdir + L"\\" + widen(file, &ok);
    const DWORD a = GetFileAttributesW(path.c_str());
    return a != INVALID_FILE_ATTRIBUTES && !(a & FILE_ATTRIBUTE_DIRECTORY);
}

void * lib_sym(void * h, const char * name) { return (void *) GetProcAddress((HMODULE) h, name); }
void   lib_close(void * h) { if (h) { FreeLibrary((HMODULE) h); } }
void * vulkan_loader() { return (void *) GetModuleHandleW(L"vulkan-1.dll"); }   // ggml-vulkan.dll loaded it

std::vector<std::string> list_dir(const LibDir & dir) {
    std::vector<std::string> names;
    WIN32_FIND_DATAW fd;
    const std::wstring pattern = dir.wdir + L"\\ggml-cpu*.dll";
    HANDLE fh = FindFirstFileExW(pattern.c_str(), FindExInfoBasic, &fd, FindExSearchNameMatch, nullptr, 0);
    if (fh == INVALID_HANDLE_VALUE) { return names; }
    do {
        if (!(fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) { names.push_back(narrow(fd.cFileName)); }
    } while (FindNextFileW(fh, &fd));
    FindClose(fh);
    return names;
}

#if defined(IRIS_GGML_DELAYLOAD)
// Resolves every delay-loaded import of `dll` now, so a missing export fails here instead of
// raising an exception in the middle of a model call. No C++ objects: SEH only.
HRESULT preflight_imports(const char * dll) {
    HRESULT hr = E_FAIL;
    __try {
        hr = __HrLoadAllImportsForDll(dll);
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        hr = E_FAIL;
    }
    return hr;
}
#endif

// Calls a backend library's ggml_backend_init() under Windows SEH so a broken third-party GPU
// driver ICD (access violation inside vkCreateInstance / vkEnumeratePhysicalDevices) falls back
// to CPU instead of crashing the brain process. No C++ objects: SEH only.
ggml_backend_reg_t safe_backend_init(ggml_backend_reg_t (*init_fn)(void)) {
    ggml_backend_reg_t reg = nullptr;
    __try {
        reg = init_fn();
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        reg = nullptr;
    }
    return reg;
}

bool ensure_directory_w(const std::wstring & path) {
    if (path.empty()) { return false; }
    const DWORD attrs = GetFileAttributesW(path.c_str());
    if (attrs != INVALID_FILE_ATTRIBUTES) { return (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0; }
    if (CreateDirectoryW(path.c_str(), nullptr) || GetLastError() == ERROR_ALREADY_EXISTS) {
        const DWORD after = GetFileAttributesW(path.c_str());
        return after != INVALID_FILE_ATTRIBUTES && (after & FILE_ATTRIBUTE_DIRECTORY) != 0;
    }
    return false;
}

std::wstring iris_local_appdata_dir_w() {
    const DWORD need = GetEnvironmentVariableW(L"LOCALAPPDATA", nullptr, 0);
    if (need == 0 || need > 16384) { return std::wstring(); }
    std::wstring local_app((size_t) need, L'\0');
    const DWORD got = GetEnvironmentVariableW(L"LOCALAPPDATA", &local_app[0], need);
    if (got == 0 || got >= need) { return std::wstring(); }
    local_app.resize((size_t) got);
    while (!local_app.empty() && (local_app.back() == L'\\' || local_app.back() == L'/')) {
        local_app.pop_back();
    }
    if (local_app.empty()) { return std::wstring(); }
    const std::wstring iris_dir = local_app + L"\\Iris";
    return ensure_directory_w(iris_dir) ? iris_dir : std::wstring();
}

#if defined(_M_X64) || defined(__x86_64__)
// Stable CPU + llama.cpp pin fingerprint for `%LOCALAPPDATA%\Iris\cpu-variant.cache`.
std::string cpu_variant_fingerprint() {
    int r0[4] = {}, r1[4] = {}, r7_0[4] = {}, r7_1[4] = {}, ext0[4] = {};
    int brand[12] = {};
    __cpuid(r0, 0);
    if (r0[0] >= 1) { __cpuid(r1, 1); }
    if (r0[0] >= 7) {
        __cpuidex(r7_0, 7, 0);
        if (r7_0[0] >= 1) { __cpuidex(r7_1, 7, 1); }
    }
    __cpuid(ext0, (int) 0x80000000u);
    if ((uint32_t) ext0[0] >= 0x80000004u) {
        __cpuid(brand + 0, (int) 0x80000002u);
        __cpuid(brand + 4, (int) 0x80000003u);
        __cpuid(brand + 8, (int) 0x80000004u);
    }
    const bool osxsave = (r1[2] & (1 << 27)) != 0;
    const uint64_t xcr0 = osxsave ? _xgetbv(0) : 0;

    uint8_t raw[128] = {};
    size_t off = 0;
    auto push = [&](const void * src, size_t n) {
        if (off + n <= sizeof(raw)) { std::memcpy(raw + off, src, n); off += n; }
    };
    push(&r1[0], 4); push(&r1[2], 4); push(&r1[3], 4);
    push(&r7_0[1], 4); push(&r7_0[2], 4); push(&r7_0[3], 4);
    push(&r7_1[0], 4); push(&xcr0, 8); push(brand, sizeof(brand));

    uint8_t digest[32] = {};
    iris_sha256(raw, off, digest);
    static const char hex[] = "0123456789abcdef";
    std::string out = "b12110:";
    out.reserve(7 + 16);
    for (int i = 0; i < 8; i++) {
        out.push_back(hex[digest[i] >> 4]);
        out.push_back(hex[digest[i] & 0x0Fu]);
    }
    return out;
}

// Predicts the highest-scoring upstream llama.cpp b12110 x64 CPU backend DLL using CPUID + XCR0
// so Iris loads 1 DLL instead of scanning and Defender-checking all 14 on startup.
const char * predict_x64_cpu_variant() {
    int r[4] = {};
    __cpuid(r, 0);
    const int max_leaf = r[0];
    if (max_leaf < 1) { return "x64"; }

    __cpuid(r, 1);
    const bool sse42   = (r[2] & (1 << 20)) != 0;
    const bool osxsave = (r[2] & (1 << 27)) != 0;
    const bool avx     = (r[2] & (1 << 28)) != 0;
    const bool fma     = (r[2] & (1 << 12)) != 0;
    const bool f16c    = (r[2] & (1 << 29)) != 0;

    const uint64_t xcr0 = osxsave ? _xgetbv(0) : 0;
    const bool os_avx    = osxsave && ((xcr0 & 0x6u) == 0x6u);
    const bool os_avx512 = os_avx && ((xcr0 & 0xE0u) == 0xE0u);
    const bool os_amx    = osxsave && ((xcr0 & (0x3ull << 17)) == (0x3ull << 17));

    bool bmi1 = false, avx2 = false, bmi2 = false;
    bool avx512f = false, avx512dq = false, avx512cd = false, avx512bw = false, avx512vl = false;
    bool avx512vbmi = false, avx512vnni = false, avx512bf16 = false;
    bool avxvnni = false, amx_tile = false, amx_int8 = false;

    if (max_leaf >= 7) {
        int r7[4] = {};
        __cpuidex(r7, 7, 0);
        bmi1       = (r7[1] & (1 << 3)) != 0;
        avx2       = (r7[1] & (1 << 5)) != 0;
        bmi2       = (r7[1] & (1 << 8)) != 0;
        avx512f    = (r7[1] & (1 << 16)) != 0;
        avx512dq   = (r7[1] & (1 << 17)) != 0;
        avx512cd   = (r7[1] & (1 << 28)) != 0;
        avx512bw   = (r7[1] & (1 << 30)) != 0;
        avx512vl   = (r7[1] & (1 << 31)) != 0;
        avx512vbmi = (r7[2] & (1 << 1)) != 0;
        avx512vnni = (r7[2] & (1 << 11)) != 0;
        amx_tile   = (r7[3] & (1 << 24)) != 0;
        amx_int8   = (r7[3] & (1 << 25)) != 0;
        if (r7[0] >= 1) {
            int r71[4] = {};
            __cpuidex(r71, 7, 1);
            avxvnni    = (r71[0] & (1 << 4)) != 0;
            avx512bf16 = (r71[0] & (1 << 5)) != 0;
        }
    }

    const bool has_haswell = os_avx && avx && avx2 && fma && f16c && bmi2;
    const bool has_skx = has_haswell && os_avx512 && avx512f && avx512dq && avx512cd && avx512bw && avx512vl;
    if (has_skx) {
        if (avx512vnni && avx512vbmi && avx512bf16 && os_amx && amx_tile && amx_int8) { return "sapphirerapids"; }
        if (avx512vnni && avx512vbmi && avx512bf16) { return "zen4"; }
        if (avx512vnni && avx512bf16) { return "cooperlake"; }
        if (avx512vnni && avx512vbmi) { return "icelake"; }
        if (avx512vnni) { return "cascadelake"; }
        if (avx512vbmi) { return "cannonlake"; }
        return "skylakex";
    }
    if (has_haswell) {
        if (avxvnni) { return "alderlake"; }
        return "haswell";
    }
    if (os_avx && avx && fma && f16c && bmi1) { return "piledriver"; }
    if (os_avx && avx && f16c) { return "ivybridge"; }
    if (os_avx && avx) { return "sandybridge"; }
    if (sse42) { return "sse42"; }
    return "x64";
}

bool is_known_x64_variant(const std::string & v) {
    static const char * const known[] = {
        "x64", "sse42", "sandybridge", "ivybridge", "piledriver", "haswell",
        "skylakex", "cannonlake", "cascadelake", "icelake", "cooperlake",
        "zen4", "alderlake", "sapphirerapids",
    };
    for (const char * k : known) {
        if (iequals(v, k)) { return true; }
    }
    return false;
}

std::string read_cached_cpu_variant(const std::string & fp) {
    const std::wstring dir = iris_local_appdata_dir_w();
    if (dir.empty()) { return std::string(); }
    const std::wstring path = dir + L"\\cpu-variant.cache";
    HANDLE hf = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                            OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (hf == INVALID_HANDLE_VALUE) { return std::string(); }
    char buf[128] = {};
    DWORD nread = 0;
    const BOOL ok = ReadFile(hf, buf, sizeof(buf) - 1, &nread, nullptr);
    CloseHandle(hf);
    if (!ok || nread == 0) { return std::string(); }
    std::string line(buf, (size_t) nread);
    while (!line.empty() && (line.back() == '\r' || line.back() == '\n' || line.back() == ' ')) {
        line.pop_back();
    }
    const size_t sep = line.find('|');
    if (sep == std::string::npos) { return std::string(); }
    if (line.substr(0, sep) != fp) { return std::string(); }
    const std::string v = line.substr(sep + 1);
    return valid_variant_name(v.c_str()) ? v : std::string();
}

void write_cached_cpu_variant(const std::string & fp, const std::string & variant) {
    if (fp.empty() || !valid_variant_name(variant.c_str())) { return; }
    const std::wstring dir = iris_local_appdata_dir_w();
    if (dir.empty()) { return; }
    const std::wstring path = dir + L"\\cpu-variant.cache";
    const std::string content = fp + "|" + variant + "\n";
    HANDLE hf = CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr,
                            CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (hf == INVALID_HANDLE_VALUE) { return; }
    DWORD written = 0;
    (void) WriteFile(hf, content.data(), (DWORD) content.size(), &written, nullptr);
    CloseHandle(hf);
}
#endif  // x64 Windows

// Configures persistent vendor Vulkan shader/pipeline disk cache environment variables BEFORE
// loading `ggml-vulkan.dll` / `vkCreateInstance`, so NVIDIA, AMD and Mesa ICDs store Iris's
// compiled SPIR-V compute pipelines in `%LOCALAPPDATA%\Iris\vulkan-cache` instead of small shared
// caches evicted by games. Respects user-set vendor env vars and `IRIS_VULKAN_CACHE_DIR`.
void configure_vulkan_shader_cache() {
    const std::string override_dir = env_string("IRIS_VULKAN_CACHE_DIR");
    if (!override_dir.empty() &&
        (iequals(override_dir, "0") || iequals(override_dir, "off") ||
         iequals(override_dir, "none") || iequals(override_dir, "false"))) {
        return;
    }

    std::wstring cache_dir;
    if (!override_dir.empty()) {
        bool ok = false;
        cache_dir = widen(override_dir, &ok);
        if (!ok || cache_dir.empty()) { return; }
        std::replace(cache_dir.begin(), cache_dir.end(), L'/', L'\\');
        if (!ensure_directory_w(cache_dir)) { return; }
    } else {
        const DWORD need = GetEnvironmentVariableW(L"LOCALAPPDATA", nullptr, 0);
        if (need == 0 || need > 16384) { return; }
        std::wstring local_app((size_t) need, L'\0');
        const DWORD got = GetEnvironmentVariableW(L"LOCALAPPDATA", &local_app[0], need);
        if (got == 0 || got >= need) { return; }
        local_app.resize((size_t) got);
        while (!local_app.empty() && (local_app.back() == L'\\' || local_app.back() == L'/')) {
            local_app.pop_back();
        }
        if (local_app.empty()) { return; }
        const std::wstring iris_dir = local_app + L"\\Iris";
        if (!ensure_directory_w(iris_dir)) { return; }
        cache_dir = iris_dir + L"\\vulkan-cache";
        if (!ensure_directory_w(cache_dir)) { return; }
    }

    // NVIDIA: dedicated directory + disable small-cache cleanup eviction.
    set_env_if_unset(L"__GL_SHADER_DISK_CACHE", L"1");
    set_env_if_unset(L"__GL_SHADER_DISK_CACHE_SKIP_CLEANUP", L"1");
    set_env_if_unset(L"__GL_SHADER_DISK_CACHE_PATH", cache_dir.c_str());
    // AMD Vulkan ICD.
    set_env_if_unset(L"AMD_VK_USE_PIPELINE_CACHE", L"1");
    set_env_if_unset(L"AMD_VK_PIPELINE_CACHE_PATH", cache_dir.c_str());
    // Mesa (RADV / ANV / Dozen).
    set_env_if_unset(L"MESA_SHADER_CACHE_DISABLE", L"false");
    set_env_if_unset(L"MESA_SHADER_CACHE_DIR", cache_dir.c_str());

    // Never log the path itself (contains Windows username).
    emit_log(IRIS_LOG_INFO, "iris_llama: Vulkan shader disk cache configured\n");
}

// The core libraries in dependency order (import tables of upstream's zip): libomp is imported by
// ggml-base and every variant; llama imports ggml and ggml-base. Loaded by absolute path so every
// later by-name request (the delay-load helper, the variants' own imports) finds them loaded.
void * g_core[4] = {nullptr, nullptr, nullptr, nullptr};

bool preload_core(const LibDir & dir) {
    static const char * const names[4] = {"libomp.dll", "ggml-base.dll", "ggml.dll", "llama.dll"};
    for (int i = 0; i < 4; i++) {
        if (g_core[i]) { continue; }
        if (i == 0 && !lib_exists(dir, names[0])) { continue; }   // a build without OpenMP has none
        unsigned long err = 0;
        g_core[i] = lib_open(dir, names[i], &err);
        if (!g_core[i]) {
            set_error("iris_backend_init: couldn't load %s from the app folder (Windows error %lu)", names[i], err);
            for (int j = i - 1; j >= 0; j--) { lib_close(g_core[j]); g_core[j] = nullptr; }
            return false;
        }
    }
#if defined(IRIS_GGML_DELAYLOAD)
    static const char * const delayed[3] = {"llama.dll", "ggml.dll", "ggml-base.dll"};
    for (const char * dll : delayed) {
        const HRESULT hr = preflight_imports(dll);
        if (FAILED(hr)) {
            set_error("iris_backend_init: %s is missing functions this build needs (0x%08lx)", dll, (unsigned long) hr);
            for (int j = 3; j >= 0; j--) { lib_close(g_core[j]); g_core[j] = nullptr; }
            return false;
        }
    }
#endif
    return true;
}

#else  // POSIX dlopen: the same selection for GGML_BACKEND_DL builds on the Mac and Linux.

const char * const kVariantPrefix = "libggml-cpu";
const char * const kVariantSuffix = ".so";   // ggml names its backends .so on macOS too
const char * const kVulkanLib     = "libggml-vulkan.so";

struct LibDir {
    std::string dir;
};

bool open_dir(const char * dir, LibDir * out) {
    if (!dir || dir[0] != '/') { set_error("iris_backend_init: the library folder must be an absolute path"); return false; }
    std::string d(dir);
    while (d.size() > 1 && d.back() == '/') { d.pop_back(); }
    out->dir = d;
    return true;
}

void * lib_open(const LibDir & dir, const std::string & file, unsigned long * err) {
    const std::string path = dir.dir + "/" + file;
    void * h = dlopen(path.c_str(), RTLD_NOW | RTLD_LOCAL);
    if (err) { *err = h ? 0 : 1; }
    return h;
}

bool lib_exists(const LibDir & dir, const std::string & file) {
    const std::string path = dir.dir + "/" + file;
    return access(path.c_str(), R_OK) == 0;
}

ggml_backend_reg_t safe_backend_init(ggml_backend_reg_t (*init_fn)(void)) {
    try { return init_fn(); } catch (...) { return nullptr; }
}

void * lib_sym(void * h, const char * name) { return dlsym(h, name); }
void * vulkan_loader() { return dlopen("libvulkan.so.1", RTLD_NOW | RTLD_LOCAL); }
void   lib_close(void * h) { if (h) { dlclose(h); } }

std::vector<std::string> list_dir(const LibDir & dir) {
    std::vector<std::string> names;
    DIR * d = opendir(dir.dir.c_str());
    if (!d) { return names; }
    while (struct dirent * e = readdir(d)) { names.emplace_back(e->d_name); }
    closedir(d);
    return names;
}

bool preload_core(const LibDir &) { return true; }   // linked normally; found through @rpath / RUNPATH

#endif

// Variant name of a CPU backend file, or false. "ggml-cpu-haswell.dll" -> "haswell";
// "ggml-cpu.dll" (a DL build without GGML_CPU_ALL_VARIANTS) -> "".
bool variant_of(const std::string & file, std::string * variant) {
    if (!istarts_with(file, kVariantPrefix) || !iends_with(file, kVariantSuffix)) { return false; }
    std::string mid = file.substr(std::strlen(kVariantPrefix), file.size() - std::strlen(kVariantPrefix) - std::strlen(kVariantSuffix));
    if (mid.empty()) { *variant = ""; return true; }
    if (mid[0] != '-' || !valid_variant_name(mid.c_str() + 1)) { return false; }
    *variant = mid.substr(1);
    return true;
}

// Scores every CPU variant in `dir` on this CPU, registers the best (or the forced one) with
// ggml, and unloads the rest. Never calls ggml_backend_load*: that converts a narrow path with
// the ANSI code page on Windows, and load_all also searches the current directory and
// GGML_BACKEND_PATH.
bool register_cpu_variant(const LibDir & dir, const char * force, std::string * chosen) {
    using score_fn = int (*)(void);
    using init_fn  = ggml_backend_reg_t (*)(void);

    void *      best_h = nullptr;
    int         best_score = 0;
    std::string best_variant;
    bool        found_forced = false;
    int         candidates = 0;

    auto try_single_variant = [&](const std::string & want_variant) -> bool {
        const std::string file = std::string(kVariantPrefix) + "-" + want_variant + kVariantSuffix;
        if (!lib_exists(dir, file)) { return false; }
        unsigned long err = 0;
        void * h = lib_open(dir, file, &err);
        if (!h) { return false; }
        auto score = (score_fn) lib_sym(h, "ggml_backend_score");
        const int s = score ? score() : 1;
        if (s > 0) {
            best_h       = h;
            best_score   = s;
            best_variant = want_variant;
            return true;
        }
        lib_close(h);
        return false;
    };

    std::vector<std::string> files;
    auto load_files = [&]() {
        if (files.empty()) {
            files = list_dir(dir);
            std::sort(files.begin(), files.end());
        }
    };

#if defined(_WIN32) && (defined(_M_X64) || defined(__x86_64__))
    std::string cpu_fp;
    bool from_cache = false;
    if (!force) {
        cpu_fp = cpu_variant_fingerprint();
        // Fast path 1: load the single cached variant for this CPU + llama.cpp pin (1 LoadLibraryExW, no dir scan).
        const std::string cached = read_cached_cpu_variant(cpu_fp);
        if (!cached.empty() && try_single_variant(cached)) {
            from_cache = true;
            emit_logf(IRIS_LOG_INFO, "iris_llama: CPU variant \"%s\" loaded from cache (1 DLL)\n", cached.c_str());
        } else {
            // Fast path 2 (cold launch): if all variant DLLs in `dir` are standard upstream x64
            // variants, probe our exact CPUID prediction first so we avoid Defender-scanning 13 DLLs.
            load_files();
            bool all_known = !files.empty();
            bool has_any_variant = false;
            for (const std::string & file : files) {
                std::string variant;
                if (!variant_of(file, &variant)) { continue; }
                has_any_variant = true;
                if (variant.empty() || !is_known_x64_variant(variant)) {
                    all_known = false;
                    break;
                }
            }
            if (has_any_variant && all_known) {
                const std::string predicted = predict_x64_cpu_variant();
                if (try_single_variant(predicted)) {
                    emit_logf(IRIS_LOG_INFO, "iris_llama: CPU variant \"%s\" selected via CPUID (1 DLL)\n",
                              predicted.c_str());
                }
            }
        }
    }
#else
    (void) try_single_variant;
#endif

    if (!best_h) {
        load_files();
        for (const std::string & file : files) {
            std::string variant;
            if (!variant_of(file, &variant)) { continue; }
            if (force && !iequals(variant, force)) { continue; }
            candidates++;
            if (force) { found_forced = true; }
            unsigned long err = 0;
            void * h = lib_open(dir, file, &err);
            if (!h) {
                emit_logf(IRIS_LOG_WARN, "iris_llama: couldn't load %s (error %lu)\n", file.c_str(), err);
                continue;
            }
            auto score = (score_fn) lib_sym(h, "ggml_backend_score");
            // A library without a score (a single-variant DL build) runs anywhere it loads.
            const int s = score ? score() : 1;
            if (s > best_score) {
                lib_close(best_h);
                best_h = h; best_score = s; best_variant = variant;
            } else {
                lib_close(h);
            }
        }
    }

    if (!best_h) {
        if (force && !found_forced) {
            set_error("iris_backend_init: there is no CPU variant \"%s\" in the app folder", force);
        } else if (force) {
            set_error("iris_backend_init: this computer's CPU can't run the \"%s\" variant", force);
        } else if (candidates == 0) {
            set_error("iris_backend_init: no CPU backend library in the app folder");
        } else {
            set_error("iris_backend_init: none of the %d CPU backend libraries runs on this computer", candidates);
        }
        return false;
    }

    auto init = (init_fn) lib_sym(best_h, "ggml_backend_init");
    ggml_backend_reg_t reg = init ? init() : nullptr;
    if (!reg || *(const int *) reg != kGgmlBackendApiVersion) {
        lib_close(best_h);
        set_error("iris_backend_init: the CPU backend library doesn't match this build of llama.cpp");
        return false;
    }
    ggml_backend_register(reg);   // the library stays loaded for the life of the process
#if defined(_WIN32) && (defined(_M_X64) || defined(__x86_64__))
    if (!force && !from_cache && !best_variant.empty()) {
        write_cached_cpu_variant(cpu_fp, best_variant);
    }
#endif
    *chosen = best_variant.empty() ? "cpu" : best_variant;
    return true;
}

// The parts of vulkan.h (1.0, fixed for good) that asking a driver who it is takes: ggml doesn't say.
struct VkInstanceInfo {
    uint32_t sType; const void * pNext; uint32_t flags; const void * app;
    uint32_t n_layers; const char * const * layers; uint32_t n_exts; const char * const * exts;
};
struct alignas(8) VkDeviceProps {   // VkPhysicalDeviceProperties, whose limits (64-bit ones too) we don't read
    uint32_t api, driver, vendor, device, type; char name[256]; uint8_t cache_uuid[16]; uint8_t rest[2048];
};
using vk_create_fn  = int32_t (*)(const VkInstanceInfo *, const void *, void **);
using vk_destroy_fn = void (*)(void *, const void *);
using vk_enum_fn    = int32_t (*)(void *, uint32_t *, void **);
using vk_props_fn   = void (*)(void *, VkDeviceProps *);

// A sum (so the order doesn't matter) over the devices called `name`: FNV-1a of the driver's version,
// the card, and the id Vulkan changes whenever programs kept on disk stop being any good. 0: unknown.
// No C++ objects: it runs under SEH on Windows, where a broken driver can fault in any of these calls.
uint64_t vulkan_driver_id(vk_create_fn create, vk_destroy_fn destroy, vk_enum_fn list, vk_props_fn props,
                          const char * name) {
    uint64_t id = 0;
    VkInstanceInfo info;
    std::memset(&info, 0, sizeof(info));
    info.sType = 1;   // VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO
    void * instance = nullptr;
    if (create(&info, nullptr, &instance) != 0 || !instance) { return 0; }
    void * devices[16] = {};
    uint32_t n = 16;
    const int32_t st = list(instance, &n, devices);
    for (uint32_t i = 0; (st == 0 || st == 5) && i < n && i < 16; i++) {   // 5: VK_INCOMPLETE
        VkDeviceProps p;
        std::memset(&p, 0, sizeof(p));
        props(devices[i], &p);
        if (std::strncmp(p.name, name, sizeof(iris_gpu_info::desc) - 1) != 0) { continue; }   // `name` was cut there
        uint64_t h = 1469598103934665603ull;
        const uint32_t who[3] = {p.driver, p.vendor, p.device};
        for (size_t b = 0; b < sizeof(who); b++)          { h = (h ^ ((const uint8_t *) who)[b]) * 1099511628211ull; }
        for (size_t b = 0; b < sizeof(p.cache_uuid); b++) { h = (h ^ p.cache_uuid[b]) * 1099511628211ull; }
        id += h;
    }
    destroy(instance, nullptr);
    return id;
}

uint64_t safe_vulkan_driver_id(vk_create_fn create, vk_destroy_fn destroy, vk_enum_fn list, vk_props_fn props,
                               const char * name) {
#if defined(_WIN32)
    __try {
        return vulkan_driver_id(create, destroy, list, props, name);
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        return 0;
    }
#else
    return vulkan_driver_id(create, destroy, list, props, name);
#endif
}

uint64_t gpu_driver_id() {
    void * h = vulkan_loader();
    if (!h) { return 0; }
    auto create  = (vk_create_fn) lib_sym(h, "vkCreateInstance");
    auto destroy = (vk_destroy_fn) lib_sym(h, "vkDestroyInstance");
    auto list    = (vk_enum_fn) lib_sym(h, "vkEnumeratePhysicalDevices");
    auto props   = (vk_props_fn) lib_sym(h, "vkGetPhysicalDeviceProperties");
    if (!create || !destroy || !list || !props) { return 0; }
    return safe_vulkan_driver_id(create, destroy, list, props, g_gpu_info.desc);
}

// Best-effort Vulkan probe: loads `ggml-vulkan.dll` from `dir` by absolute path (system32 only
// for `vulkan-1.dll`), selects the best hardware GPU (discrete > integrated, rejecting software
// rasterizers), and registers the backend. Any failure (missing driver, broken ICD, no hardware
// GPU, or IRIS_LLAMA_GPU=off) is non-fatal and leaves Iris cleanly on CPU.
void try_register_vulkan(const LibDir & dir) {
    using init_fn = ggml_backend_reg_t (*)(void);
    if (env_gpu_disabled()) {
        emit_log(IRIS_LOG_INFO, "iris_llama: Vulkan disabled by IRIS_LLAMA_GPU; using CPU\n");
        return;
    }
    if (!lib_exists(dir, kVulkanLib)) { return; }
#if defined(_WIN32)
    configure_vulkan_shader_cache();
#endif

    unsigned long err = 0;
    void * h = lib_open(dir, kVulkanLib, &err);
    if (!h) {
        emit_logf(IRIS_LOG_INFO, "iris_llama: %s not loaded (error %lu; no Vulkan driver?); using CPU\n",
                  kVulkanLib, err);
        return;
    }
    auto init = (init_fn) lib_sym(h, "ggml_backend_init");
    if (!init) {
        lib_close(h);
        emit_logf(IRIS_LOG_WARN, "iris_llama: %s has no ggml_backend_init; using CPU\n", kVulkanLib);
        return;
    }
    ggml_backend_reg_t reg = safe_backend_init(init);
    if (!reg) {
        emit_logf(IRIS_LOG_WARN, "iris_llama: %s failed to initialise (driver error?); using CPU\n", kVulkanLib);
        return;
    }
    if (*(const int *) reg != kGgmlBackendApiVersion) {
        emit_logf(IRIS_LOG_WARN, "iris_llama: %s ABI mismatch; using CPU\n", kVulkanLib);
        return;
    }

    const size_t count = ggml_backend_reg_dev_count(reg);
    const int forced_idx = env_gpu_forced_index();
    ggml_backend_dev_t best_dev = nullptr;
    iris_gpu_info      best_info{};
    int                best_rank = 0;
    uint64_t           best_mem  = 0;

    for (size_t i = 0; i < count; i++) {
        ggml_backend_dev_t dev = ggml_backend_reg_dev_get(reg, i);
        if (!dev) { continue; }
        struct ggml_backend_dev_props props{};
        ggml_backend_dev_get_props(dev, &props);
        if (props.type != GGML_BACKEND_DEVICE_TYPE_GPU && props.type != GGML_BACKEND_DEVICE_TYPE_IGPU) {
            continue;
        }
        // Test knob: IRIS_LLAMA_GPU_SOFTWARE=1 lets a software Vulkan driver (lavapipe) stand in for
        // a graphics card, so the GPU path runs where there is none (scripts/gpu-check.sh).
        if (is_software_gpu_desc(props.description) && env_string("IRIS_LLAMA_GPU_SOFTWARE") != "1") {
            emit_logf(IRIS_LOG_INFO, "iris_llama: skipping software Vulkan adapter \"%s\"\n",
                      props.description ? props.description : "");
            continue;
        }
        if (forced_idx >= 0 && (int) i != forced_idx) { continue; }

        const int rank = (props.type == GGML_BACKEND_DEVICE_TYPE_GPU) ? 2 : 1;
        const uint64_t mem = props.memory_free > 0 ? (uint64_t) props.memory_free : (uint64_t) props.memory_total;
        if (!best_dev || rank > best_rank || (rank == best_rank && mem > best_mem)) {
            best_dev  = dev;
            best_rank = rank;
            best_mem  = mem;
            std::memset(&best_info, 0, sizeof(best_info));
            best_info.available  = true;
            best_info.kind       = (props.type == GGML_BACKEND_DEVICE_TYPE_GPU) ? IRIS_GPU_DISCRETE : IRIS_GPU_INTEGRATED;
            best_info.vram_free  = (uint64_t) props.memory_free;
            best_info.vram_total = (uint64_t) props.memory_total;
            copy_out(props.name ? props.name : "", best_info.name, sizeof(best_info.name));
            copy_out(props.description ? props.description : "", best_info.desc, sizeof(best_info.desc));
        }
    }

    if (!best_dev) {
        // Leave the library loaded without registering `reg`: FreeLibrary after vkCreateInstance
        // can deadlock inside buggy Vulkan ICD DllMain teardown.
        emit_log(IRIS_LOG_INFO, "iris_llama: no usable hardware Vulkan GPU found; using CPU\n");
        return;
    }

    ggml_backend_register(reg);
    g_gpu_dev  = best_dev;
    g_gpu_info = best_info;
    emit_logf(IRIS_LOG_INFO, "iris_llama: Vulkan GPU %s (%s, %.1f/%.1f GB free, %s)\n",
              g_gpu_info.name, g_gpu_info.desc,
              (double) g_gpu_info.vram_free / (1024.0 * 1024.0 * 1024.0),
              (double) g_gpu_info.vram_total / (1024.0 * 1024.0 * 1024.0),
              g_gpu_info.kind == IRIS_GPU_DISCRETE ? "discrete" : "integrated");
}

#endif  // IRIS_GGML_DL

constexpr uint32_t kMaxPrefixSlots         = 16u;
constexpr uint32_t kSlotPrefixTokensBudget = 512u;

// Clears ONLY active sequence 0, leaving persistent prefix slots (1..n_prefix_slots) intact.
void clear_active_seq(iris_session * s) {
    if (s->n_prefix_slots > 0) {
        llama_memory_seq_rm(s->mem, 0, -1, -1);
    } else {
        llama_memory_clear(s->mem, false);
    }
    s->n_past    = 0;
    s->dirty     = false;
    s->kept_rows = 0;
}

// ---- sessions: decode plumbing ----

struct ActiveCancel {
    iris_session * s;
    ActiveCancel(iris_session * s_, iris_cancel * c) : s(s_) { s->active.store(c, std::memory_order_release); }
    ~ActiveCancel() { s->active.store(nullptr, std::memory_order_release); }
    ActiveCancel(const ActiveCancel &) = delete;
    ActiveCancel & operator=(const ActiveCancel &) = delete;
};

// Called by ggml's compute thread 0 after every graph node: one or two relaxed atomic loads.
bool abort_callback(void * data) {
    auto * s = static_cast<iris_session *>(data);
    if (s->shutdown.load(std::memory_order_relaxed)) { return true; }
    iris_cancel * c = s->active.load(std::memory_order_acquire);
    return c != nullptr && c->fired.load(std::memory_order_relaxed);
}

bool stop_requested(const iris_session * s, const iris_cancel * c) {
    return s->shutdown.load(std::memory_order_relaxed) || (c && c->fired.load(std::memory_order_acquire));
}

bool valid_token(const iris_session * s, llama_token t) { return t >= 0 && t < s->n_vocab; }

// Fills the shared batch: tokens at positions p0.., sequence 0. `n` <= n_ubatch (checked by callers).
void fill_batch(iris_session * s, int32_t n, llama_pos p0, const llama_token * head, int32_t n_head,
                const llama_token * tail, bool logits_all, bool logits_last) {
    llama_batch & b = s->batch;
    for (int32_t i = 0; i < n; i++) {
        b.token[i]     = i < n_head ? head[i] : tail[i - n_head];
        b.pos[i]       = p0 + i;
        b.n_seq_id[i]  = 1;
        b.seq_id[i][0] = 0;
        b.logits[i]    = (int8_t) (logits_all || (logits_last && i == n - 1));
    }
    b.n_tokens = n;
}

void free_retired_samplers(iris_session * s) {
    for (llama_sampler * old : s->backend_retired) { llama_sampler_free(old); }
    s->backend_retired.clear();
}

iris_status broken(iris_session * s, const char * fn, const char * what);

// The one place llama_decode is called. Any failure leaves the session DIRTY (processed ubatches
// stay in memory, and an aborted hybrid sequence can't be trimmed back: research §1).
iris_status decode(iris_session * s, const char * fn) {
    if (s->addon_on != s->addon_applied) {
        // Here and not where it's asked for: a change that is taken back before anything was read
        // costs nothing, and llama.cpp never sees two without a decode between them (it tells an old
        // plan from a new one by where the list of add-ons lies in memory).
        llama_adapter_lora * one[1] = {s->model->addon};
        float scale[1] = {1.0f};
        if (llama_set_adapters_lora(s->ctx, one, s->addon_on ? 1 : 0, scale) != 0) {
            return broken(s, fn, "llama.cpp couldn't switch the add-on");
        }
        s->addon_applied = s->addon_on;
    }
    const int32_t r = llama_decode(s->ctx, s->batch);
    if (r == 0) {
        free_retired_samplers(s);   // the context's graph is a new one, with the picker it has now
        return IRIS_OK;
    }
    s->dirty = true;
    switch (r) {
        case 2:
            set_error("%s: cancelled", fn);
            return IRIS_CANCELLED;
        case 1:
            set_error("%s: no room left in the context (llama_decode 1)", fn);
            return IRIS_E_CONTEXT_FULL;
        case -2:
            set_error("%s: couldn't allocate compute memory (llama_decode -2)", fn);
            return IRIS_E_NOMEM;
        default:
            set_error("%s: llama_decode failed (%d)", fn, r);
            return IRIS_E_DECODE;
    }
}

iris_status cancelled_before(iris_session * s, const char * fn) {
    s->dirty = true;
    set_error("%s: cancelled", fn);
    return IRIS_CANCELLED;
}

iris_status broken(iris_session * s, const char * fn, const char * what) {
    s->dirty = true;
    set_error("%s: %s", fn, what);
    return IRIS_E_INTERNAL;
}

#if (defined(__x86_64__) || defined(_M_X64)) && (defined(__clang__) || defined(__GNUC__))
bool cpu_has_avx2_runtime() {
    static const bool has = []() -> bool {
#if defined(_WIN32)
        int r[4] = {};
        __cpuid(r, 0);
        if (r[0] < 7) { return false; }
        __cpuid(r, 1);
        const bool osxsave = (r[2] & (1 << 27)) != 0;
        const bool avx     = (r[2] & (1 << 28)) != 0;
        if (!osxsave || !avx) { return false; }
        if ((_xgetbv(0) & 0x6u) != 0x6u) { return false; }
        __cpuidex(r, 7, 0);
        return (r[1] & (1 << 5)) != 0;
#else
        return __builtin_cpu_supports("avx2");
#endif
    }();
    return has;
}

__attribute__((target("avx2")))
int32_t argmax_first_avx2(const float * row, int32_t n) {
    __m256 v0 = _mm256_loadu_ps(row + 0);
    __m256 v1 = _mm256_loadu_ps(row + 8);
    __m256 v2 = _mm256_loadu_ps(row + 16);
    __m256 v3 = _mm256_loadu_ps(row + 24);
    const __m256 nan_chk = _mm256_or_ps(
        _mm256_or_ps(_mm256_cmp_ps(v0, v0, _CMP_UNORD_Q), _mm256_cmp_ps(v1, v1, _CMP_UNORD_Q)),
        _mm256_or_ps(_mm256_cmp_ps(v2, v2, _CMP_UNORD_Q), _mm256_cmp_ps(v3, v3, _CMP_UNORD_Q)));
    if (_mm256_movemask_ps(nan_chk) != 0) {
        return -1;
    }
    const __m256i base = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
    __m256i i0 = base;
    __m256i i1 = _mm256_add_epi32(base, _mm256_set1_epi32(8));
    __m256i i2 = _mm256_add_epi32(base, _mm256_set1_epi32(16));
    __m256i i3 = _mm256_add_epi32(base, _mm256_set1_epi32(24));
    const __m256i step32 = _mm256_set1_epi32(32);
    __m256i c0 = _mm256_add_epi32(i0, step32);
    __m256i c1 = _mm256_add_epi32(i1, step32);
    __m256i c2 = _mm256_add_epi32(i2, step32);
    __m256i c3 = _mm256_add_epi32(i3, step32);

    int32_t j = 32;
    for (; j + 31 < n; j += 32) {
        const __m256 x0 = _mm256_loadu_ps(row + j + 0);
        const __m256 x1 = _mm256_loadu_ps(row + j + 8);
        const __m256 x2 = _mm256_loadu_ps(row + j + 16);
        const __m256 x3 = _mm256_loadu_ps(row + j + 24);
        const __m256 m0 = _mm256_cmp_ps(x0, v0, _CMP_GT_OQ);
        const __m256 m1 = _mm256_cmp_ps(x1, v1, _CMP_GT_OQ);
        const __m256 m2 = _mm256_cmp_ps(x2, v2, _CMP_GT_OQ);
        const __m256 m3 = _mm256_cmp_ps(x3, v3, _CMP_GT_OQ);
        v0 = _mm256_blendv_ps(v0, x0, m0);
        v1 = _mm256_blendv_ps(v1, x1, m1);
        v2 = _mm256_blendv_ps(v2, x2, m2);
        v3 = _mm256_blendv_ps(v3, x3, m3);
        i0 = _mm256_blendv_epi8(i0, c0, _mm256_castps_si256(m0));
        i1 = _mm256_blendv_epi8(i1, c1, _mm256_castps_si256(m1));
        i2 = _mm256_blendv_epi8(i2, c2, _mm256_castps_si256(m2));
        i3 = _mm256_blendv_epi8(i3, c3, _mm256_castps_si256(m3));
        c0 = _mm256_add_epi32(c0, step32);
        c1 = _mm256_add_epi32(c1, step32);
        c2 = _mm256_add_epi32(c2, step32);
        c3 = _mm256_add_epi32(c3, step32);
    }

    alignas(32) float   vals[32];
    alignas(32) int32_t idxs[32];
    _mm256_storeu_ps(vals + 0,  v0); _mm256_storeu_si256((__m256i *) (idxs + 0),  i0);
    _mm256_storeu_ps(vals + 8,  v1); _mm256_storeu_si256((__m256i *) (idxs + 8),  i1);
    _mm256_storeu_ps(vals + 16, v2); _mm256_storeu_si256((__m256i *) (idxs + 16), i2);
    _mm256_storeu_ps(vals + 24, v3); _mm256_storeu_si256((__m256i *) (idxs + 24), i3);

    int32_t best = idxs[0];
    float   bv   = vals[0];
    for (int k = 1; k < 32; k++) {
        if (vals[k] > bv || (vals[k] == bv && idxs[k] < best)) {
            bv   = vals[k];
            best = idxs[k];
        }
    }
    for (; j < n; j++) {
        if (row[j] > bv) { bv = row[j]; best = j; }
    }
    return best;
}

// Baseline x86-64 SSE2 16-wide strict first-maximum scan for pre-AVX2 Windows PCs (Core 2 /
// Sandy Bridge / Ivy Bridge / Celeron / Pentium Silver): ~3-4x faster than scalar over 248K vocab.
int32_t argmax_first_sse2(const float * row, int32_t n) {
    __m128 v0 = _mm_loadu_ps(row + 0);
    __m128 v1 = _mm_loadu_ps(row + 4);
    __m128 v2 = _mm_loadu_ps(row + 8);
    __m128 v3 = _mm_loadu_ps(row + 12);
    const __m128 nan_chk = _mm_or_ps(
        _mm_or_ps(_mm_cmpunord_ps(v0, v0), _mm_cmpunord_ps(v1, v1)),
        _mm_or_ps(_mm_cmpunord_ps(v2, v2), _mm_cmpunord_ps(v3, v3)));
    if (_mm_movemask_ps(nan_chk) != 0) {
        return -1;
    }
    const __m128i base = _mm_setr_epi32(0, 1, 2, 3);
    __m128i i0 = base;
    __m128i i1 = _mm_add_epi32(base, _mm_set1_epi32(4));
    __m128i i2 = _mm_add_epi32(base, _mm_set1_epi32(8));
    __m128i i3 = _mm_add_epi32(base, _mm_set1_epi32(12));
    const __m128i step16 = _mm_set1_epi32(16);
    __m128i c0 = _mm_add_epi32(i0, step16);
    __m128i c1 = _mm_add_epi32(i1, step16);
    __m128i c2 = _mm_add_epi32(i2, step16);
    __m128i c3 = _mm_add_epi32(i3, step16);

    int32_t j = 16;
    for (; j + 15 < n; j += 16) {
        const __m128 x0 = _mm_loadu_ps(row + j + 0);
        const __m128 x1 = _mm_loadu_ps(row + j + 4);
        const __m128 x2 = _mm_loadu_ps(row + j + 8);
        const __m128 x3 = _mm_loadu_ps(row + j + 12);
        const __m128 m0 = _mm_cmpgt_ps(x0, v0);
        const __m128 m1 = _mm_cmpgt_ps(x1, v1);
        const __m128 m2 = _mm_cmpgt_ps(x2, v2);
        const __m128 m3 = _mm_cmpgt_ps(x3, v3);
        v0 = _mm_or_ps(_mm_and_ps(m0, x0), _mm_andnot_ps(m0, v0));
        v1 = _mm_or_ps(_mm_and_ps(m1, x1), _mm_andnot_ps(m1, v1));
        v2 = _mm_or_ps(_mm_and_ps(m2, x2), _mm_andnot_ps(m2, v2));
        v3 = _mm_or_ps(_mm_and_ps(m3, x3), _mm_andnot_ps(m3, v3));
        const __m128i mi0 = _mm_castps_si128(m0);
        const __m128i mi1 = _mm_castps_si128(m1);
        const __m128i mi2 = _mm_castps_si128(m2);
        const __m128i mi3 = _mm_castps_si128(m3);
        i0 = _mm_or_si128(_mm_and_si128(mi0, c0), _mm_andnot_si128(mi0, i0));
        i1 = _mm_or_si128(_mm_and_si128(mi1, c1), _mm_andnot_si128(mi1, i1));
        i2 = _mm_or_si128(_mm_and_si128(mi2, c2), _mm_andnot_si128(mi2, i2));
        i3 = _mm_or_si128(_mm_and_si128(mi3, c3), _mm_andnot_si128(mi3, i3));
        c0 = _mm_add_epi32(c0, step16);
        c1 = _mm_add_epi32(c1, step16);
        c2 = _mm_add_epi32(c2, step16);
        c3 = _mm_add_epi32(c3, step16);
    }

    alignas(16) float   vals[16];
    alignas(16) int32_t idxs[16];
    _mm_storeu_ps(vals + 0,  v0); _mm_storeu_si128((__m128i *) (idxs + 0),  i0);
    _mm_storeu_ps(vals + 4,  v1); _mm_storeu_si128((__m128i *) (idxs + 4),  i1);
    _mm_storeu_ps(vals + 8,  v2); _mm_storeu_si128((__m128i *) (idxs + 8),  i2);
    _mm_storeu_ps(vals + 12, v3); _mm_storeu_si128((__m128i *) (idxs + 12), i3);

    int32_t best = idxs[0];
    float   bv   = vals[0];
    for (int k = 1; k < 16; k++) {
        if (vals[k] > bv || (vals[k] == bv && idxs[k] < best)) {
            bv   = vals[k];
            best = idxs[k];
        }
    }
    for (; j < n; j++) {
        if (row[j] > bv) { bv = row[j]; best = j; }
    }
    return best;
}
#elif defined(__aarch64__) || defined(_M_ARM64)
// ARM64 NEON 16-wide strict first-maximum scan for Windows on ARM (Snapdragon X / Apple Silicon VMs)
// and macOS ARM64: ~3-4x faster than scalar over 248K vocab with bit-exact NaN fallback.
int32_t argmax_first_neon(const float * row, int32_t n) {
    float32x4_t v0 = vld1q_f32(row + 0);
    float32x4_t v1 = vld1q_f32(row + 4);
    float32x4_t v2 = vld1q_f32(row + 8);
    float32x4_t v3 = vld1q_f32(row + 12);
    // NaN check: x == x is all-ones only for non-NaN lanes.
    const uint32x4_t ord = vandq_u32(
        vandq_u32(vceqq_f32(v0, v0), vceqq_f32(v1, v1)),
        vandq_u32(vceqq_f32(v2, v2), vceqq_f32(v3, v3)));
    if (vminvq_u32(ord) == 0u) {
        return -1;
    }
    const int32_t base_arr[4] = {0, 1, 2, 3};
    const int32x4_t base = vld1q_s32(base_arr);
    int32x4_t i0 = base;
    int32x4_t i1 = vaddq_s32(base, vdupq_n_s32(4));
    int32x4_t i2 = vaddq_s32(base, vdupq_n_s32(8));
    int32x4_t i3 = vaddq_s32(base, vdupq_n_s32(12));
    const int32x4_t step16 = vdupq_n_s32(16);
    int32x4_t c0 = vaddq_s32(i0, step16);
    int32x4_t c1 = vaddq_s32(i1, step16);
    int32x4_t c2 = vaddq_s32(i2, step16);
    int32x4_t c3 = vaddq_s32(i3, step16);

    int32_t j = 16;
    for (; j + 15 < n; j += 16) {
        const float32x4_t x0 = vld1q_f32(row + j + 0);
        const float32x4_t x1 = vld1q_f32(row + j + 4);
        const float32x4_t x2 = vld1q_f32(row + j + 8);
        const float32x4_t x3 = vld1q_f32(row + j + 12);
        const uint32x4_t m0 = vcgtq_f32(x0, v0);
        const uint32x4_t m1 = vcgtq_f32(x1, v1);
        const uint32x4_t m2 = vcgtq_f32(x2, v2);
        const uint32x4_t m3 = vcgtq_f32(x3, v3);
        v0 = vbslq_f32(m0, x0, v0);
        v1 = vbslq_f32(m1, x1, v1);
        v2 = vbslq_f32(m2, x2, v2);
        v3 = vbslq_f32(m3, x3, v3);
        i0 = vbslq_s32(m0, c0, i0);
        i1 = vbslq_s32(m1, c1, i1);
        i2 = vbslq_s32(m2, c2, i2);
        i3 = vbslq_s32(m3, c3, i3);
        c0 = vaddq_s32(c0, step16);
        c1 = vaddq_s32(c1, step16);
        c2 = vaddq_s32(c2, step16);
        c3 = vaddq_s32(c3, step16);
    }

    float   vals[16];
    int32_t idxs[16];
    vst1q_f32(vals + 0,  v0); vst1q_s32(idxs + 0,  i0);
    vst1q_f32(vals + 4,  v1); vst1q_s32(idxs + 4,  i1);
    vst1q_f32(vals + 8,  v2); vst1q_s32(idxs + 8,  i2);
    vst1q_f32(vals + 12, v3); vst1q_s32(idxs + 12, i3);

    int32_t best = idxs[0];
    float   bv   = vals[0];
    for (int k = 1; k < 16; k++) {
        if (vals[k] > bv || (vals[k] == bv && idxs[k] < best)) {
            bv   = vals[k];
            best = idxs[k];
        }
    }
    for (; j < n; j++) {
        if (row[j] > bv) { bv = row[j]; best = j; }
    }
    return best;
}
#endif

// Strict first-maximum scan over `n >= 1` logits: AVX2 32-wide / SSE2 16-wide on x64,
// NEON 16-wide on ARM64, 4-way scalar fallback.
int32_t argmax_first(const float * row, int32_t n) {
#if (defined(__x86_64__) || defined(_M_X64)) && (defined(__clang__) || defined(__GNUC__))
    if (n >= 32 && cpu_has_avx2_runtime()) {
        const int32_t avx = argmax_first_avx2(row, n);
        if (avx >= 0) { return avx; }
    } else if (n >= 16) {
        const int32_t sse = argmax_first_sse2(row, n);
        if (sse >= 0) { return sse; }
    }
#elif defined(__aarch64__) || defined(_M_ARM64)
    if (n >= 16) {
        const int32_t neon = argmax_first_neon(row, n);
        if (neon >= 0) { return neon; }
    }
#endif
    if (n >= 4 && !(std::isnan(row[0]) || std::isnan(row[1]) || std::isnan(row[2]) || std::isnan(row[3]))) {
        int32_t b0 = 0, b1 = 1, b2 = 2, b3 = 3;
        float   v0 = row[0], v1 = row[1], v2 = row[2], v3 = row[3];
        int32_t j = 4;
        for (; j + 3 < n; j += 4) {
            const float x0 = row[j], x1 = row[j + 1], x2 = row[j + 2], x3 = row[j + 3];
            if (x0 > v0) { v0 = x0; b0 = j; }
            if (x1 > v1) { v1 = x1; b1 = j + 1; }
            if (x2 > v2) { v2 = x2; b2 = j + 2; }
            if (x3 > v3) { v3 = x3; b3 = j + 3; }
        }
        int32_t best = b0;
        float   bv   = v0;
        if (v1 > bv || (v1 == bv && b1 < best)) { bv = v1; best = b1; }
        if (v2 > bv || (v2 == bv && b2 < best)) { bv = v2; best = b2; }
        if (v3 > bv || (v3 == bv && b3 < best)) { bv = v3; best = b3; }
        for (; j < n; j++) {
            if (row[j] > bv) { bv = row[j]; best = j; }
        }
        return best;
    }
    int32_t best = 0;
    for (int32_t j = 1; j < n; j++) {
        if (row[j] > row[best]) { best = j; }
    }
    return best;
}

bool token_is_biased_or_suppressed(const iris_session * s, int32_t tok) {
    for (const llama_logit_bias & b : s->biases) {
        if (b.token == tok) { return true; }
    }
    for (llama_token t : s->suppress) {
        if (t == tok) { return true; }
    }
    return false;
}

constexpr size_t  kBackendTopKMaxBiases = 16u;
constexpr int32_t kBackendTopKCandidates = 24;

// Gives the context a fresh copy of `pattern` (nullptr: none, the host picks). llama.cpp sets a chain
// up each time it's installed and aborts the whole process if that chain was ever installed before,
// so no chain goes in twice: Iris 0.9.12 to 0.15.1 put the same one back when a tone followed a Fix,
// and stopped on every PC using its graphics card. All installing and removing goes through here.
// Replaced copies are kept until a decode succeeds, however many changes come first (a cancelled
// check changes the picker and decodes nothing): until then the context's last graph names one.
bool install_backend_sampler(iris_session * s, const llama_sampler * pattern) {
    s->backend_retired.reserve(s->backend_retired.size() + 1);   // may throw: before anything changes
    llama_sampler * fresh = pattern ? llama_sampler_clone(pattern) : nullptr;
    const bool ok = llama_set_sampler(s->ctx, 0, fresh) && (fresh != nullptr) == (pattern != nullptr);
    if (!ok && fresh) {
        // Declined: the context has dropped the one it had and doesn't hold this one.
        llama_sampler_free(fresh);
        fresh = nullptr;
    }
    if (s->backend_installed) { s->backend_retired.push_back(s->backend_installed); }
    s->backend_installed = fresh;
    return ok;
}

void sync_backend_sampler(iris_session * s) {
    if (!s || !s->ctx) { return; }
    const size_t neg_count = s->biases.size() + s->suppress.size();
    iris_session::BackendSamplerMode want = iris_session::kBackendNone;
    if (!s->keep_logits && s->temperature <= 0.0f && (s->backend_greedy || s->backend_topk)) {
        if (neg_count == 0 && s->backend_greedy && s->backend_greedy_supported) {
            want = iris_session::kBackendGreedy;
        } else if (!s->has_positive_bias && neg_count > 0 && neg_count <= kBackendTopKMaxBiases &&
                   s->backend_topk && s->backend_topk_supported) {
            want = iris_session::kBackendTopK;
        }
    }
    if (want == s->backend_mode) { return; }
    if (want == iris_session::kBackendGreedy) {
        if (install_backend_sampler(s, s->backend_greedy)) {
            s->backend_mode = iris_session::kBackendGreedy;
        } else {
            s->backend_greedy_supported = false;
            s->backend_mode = iris_session::kBackendNone;
        }
    } else if (want == iris_session::kBackendTopK) {
        if (install_backend_sampler(s, s->backend_topk)) {
            s->backend_mode = iris_session::kBackendTopK;
        } else {
            s->backend_topk_supported = false;
            s->backend_mode = iris_session::kBackendNone;
        }
    } else {
        (void) install_backend_sampler(s, nullptr);
        s->backend_mode = iris_session::kBackendNone;
    }
}

// Biased logits row for batch index `idx` into s->row (when biases, suppression or a kept copy
// need it) and its first maximum.
iris_status pick_greedy(iris_session * s, int32_t idx, int32_t keep_row, llama_token * out, const char * fn) {
    // GPU backend sampling fast path 1: unbiased greedy reads the 4-byte argmax token directly
    // instead of pulling a ~1 MB logits row over PCIe.
    if (keep_row < 0 && s->backend_mode == iris_session::kBackendGreedy) {
        const llama_token sampled = llama_get_sampled_token_ith(s->ctx, idx);
        if (valid_token(s, sampled)) {
            *out = sampled;
            return IRIS_OK;
        }
        (void) install_backend_sampler(s, nullptr);
        s->backend_mode             = iris_session::kBackendNone;
        s->backend_greedy_supported = false;
    }
    // GPU backend sampling fast path 2 (Hybrid Edit Fix negative biases): top-K (K = 24 > 16
    // negative biases) pulls ~192 bytes/row instead of ~1 MB/row. By the Pigeonhole Principle,
    // whenever `best_val > min_raw` (every token outside top-K has raw logit <= min_raw and
    // bias <= 0), the winner among the K candidates is bit-exact with full-vocab biased argmax.
    if (keep_row < 0 && s->backend_mode == iris_session::kBackendTopK && !s->has_positive_bias) {
        const float * sl       = llama_get_sampled_logits_ith(s->ctx, idx);
        const uint32_t nl      = llama_get_sampled_logits_count_ith(s->ctx, idx);
        const llama_token * sc = llama_get_sampled_candidates_ith(s->ctx, idx);
        const uint32_t nc      = llama_get_sampled_candidates_count_ith(s->ctx, idx);
        if (sl && sc && nl > 0 && nl == nc && nl > s->biases.size() + s->suppress.size()) {
            bool has_nan       = false;
            float min_raw      = INFINITY;
            float best_val     = -INFINITY;
            llama_token best_t = -1;
            for (uint32_t i = 0; i < nl; i++) {
                const llama_token tok = sc[i];
                const float raw       = sl[i];
                if (!valid_token(s, tok) || std::isnan(raw)) {
                    has_nan = true;
                    break;
                }
                if (raw < min_raw) { min_raw = raw; }
                float adj = raw;
                bool suppressed = false;
                for (llama_token st : s->suppress) {
                    if (st == tok) { suppressed = true; break; }
                }
                if (suppressed) {
                    adj = -INFINITY;
                } else {
                    for (const llama_logit_bias & b : s->biases) {
                        if (b.token == tok) { adj += b.bias; break; }
                    }
                }
                if (best_t < 0 || adj > best_val || (adj == best_val && tok < best_t)) {
                    best_val = adj;
                    best_t   = tok;
                }
            }
            if (!has_nan && valid_token(s, best_t)) {
                if (best_val > min_raw || nl >= (uint32_t) s->n_vocab || llama_get_logits_ith(s->ctx, idx) == nullptr) {
                    *out = best_t;
                    return IRIS_OK;
                }
            }
        } else {
            (void) install_backend_sampler(s, nullptr);
            s->backend_mode           = iris_session::kBackendNone;
            s->backend_topk_supported = false;
        }
    }
    const float * lg = llama_get_logits_ith(s->ctx, idx);
    if (!lg) { return broken(s, fn, "no logits for that row"); }
    // Zero-copy fast path: when all active biases are non-positive (e.g. Hybrid Edit penalties)
    // and we don't need to keep a copy of the row, scan `lg` directly. If the raw first-maximum
    // isn't biased or suppressed, no non-positive adjustment can beat it (skips ~1 MB memcpy/tok).
    if (keep_row < 0 && !s->has_positive_bias) {
        const int32_t raw_best = argmax_first(lg, s->n_vocab);
        if (!token_is_biased_or_suppressed(s, raw_best)) {
            *out = raw_best;
            return IRIS_OK;
        }
    }
    const float * row = lg;
    if (!s->biases.empty() || !s->suppress.empty() || keep_row >= 0) {
        std::memcpy(s->row.data(), lg, sizeof(float) * (size_t) s->n_vocab);
        for (const llama_logit_bias & b : s->biases) { s->row[(size_t) b.token] += b.bias; }
        for (llama_token t : s->suppress) { s->row[(size_t) t] = -INFINITY; }
        row = s->row.data();
        if (keep_row >= 0) {
            std::memcpy(s->kept.data() + (size_t) keep_row * (size_t) s->n_vocab, row, sizeof(float) * (size_t) s->n_vocab);
        }
    }
    *out = argmax_first(row, s->n_vocab);
    return IRIS_OK;
}

// Samples the token after the last decode's output row `idx` with the session's sampling.
iris_status sample_next(iris_session * s, int32_t idx, llama_token * out, const char * fn) {
    if (s->keep_logits) {
        s->kept.resize((size_t) s->n_vocab);
        s->kept_rows = 1;
    }
    if (s->temperature <= 0.0f || !s->chain) {
        return pick_greedy(s, idx, s->keep_logits ? 0 : -1, out, fn);
    }
    if (s->keep_logits) {
        // Keep the biased row for the test hook; the chain applies the same biases itself.
        llama_token ignored = 0;
        const iris_status st = pick_greedy(s, idx, 0, &ignored, fn);
        if (st != IRIS_OK) { return st; }
    }
    if (!llama_get_logits_ith(s->ctx, idx)) { return broken(s, fn, "no logits for that row"); }
    const llama_token t = llama_sampler_sample(s->chain, s->ctx, idx);
    if (!valid_token(s, t)) { return broken(s, fn, "the sampler returned no token"); }
    *out = t;
    return IRIS_OK;
}

// Appends toks at n_past in chunks of n_ubatch. Logits only on the very last token when
// `want_last_logits`. Checks the cancel token between chunks (and ggml checks it per node).
iris_status prefill_chunks(iris_session * s, const llama_token * toks, int32_t n, iris_cancel * cancel,
                           bool want_last_logits, const char * fn) {
    for (int32_t off = 0; off < n; off += (int32_t) s->n_ubatch) {
        if (stop_requested(s, cancel)) { return cancelled_before(s, fn); }
        const int32_t m = std::min<int32_t>((int32_t) s->n_ubatch, n - off);
        fill_batch(s, m, s->n_past, toks + off, m, nullptr, false, want_last_logits && off + m == n);
        const iris_status st = decode(s, fn);
        if (st != IRIS_OK) { return st; }
        s->n_past += m;
    }
    if (llama_memory_seq_pos_max(s->mem, 0) != s->n_past - 1) {
        return broken(s, fn, "the sequence doesn't end where it should after prefill");
    }
    return IRIS_OK;
}

void free_session(iris_session * s) {
    if (!s) { return; }
    if (s->ctx) {
        llama_detach_threadpool(s->ctx);
        llama_free(s->ctx);
        s->ctx = nullptr;
    }
    if (g_tp_free) {
        if (s->tp_batch && s->tp_batch != s->tp) { g_tp_free(s->tp_batch); }
        if (s->tp) { g_tp_free(s->tp); }
    }
    s->tp = s->tp_batch = nullptr;
    if (s->chain) { llama_sampler_free(s->chain); s->chain = nullptr; }
    // Only now that the context, and the graph naming them, is gone.
    free_retired_samplers(s);
    for (llama_sampler ** b : {&s->backend_greedy, &s->backend_topk, &s->backend_installed}) {
        if (*b) { llama_sampler_free(*b); *b = nullptr; }
    }
    if (s->batch_ok) { llama_batch_free(s->batch); s->batch_ok = false; }
    delete s;
}

iris_status nomem(const char * fn) {
    set_error("%s: out of memory", fn);
    return IRIS_E_NOMEM;
}

iris_status internal(const char * fn) {
    set_error("%s: internal error (exception)", fn);
    return IRIS_E_INTERNAL;
}

// Runs a session operation; any exception marks the session dirty.
template <class F>
iris_status session_guard(iris_session * s, const char * fn, F && body) {
    try {
        return body();
    } catch (const std::bad_alloc &) {
        if (s) { s->dirty = true; }
        return nomem(fn);
    } catch (...) {
        if (s) { s->dirty = true; }
        return internal(fn);
    }
}

bool backend_ready(const char * fn) {
    if (g_backend_ready.load(std::memory_order_acquire)) { return true; }
    set_error("%s: call iris_backend_init first", fn);
    return false;
}

} // namespace

extern "C" {

int32_t iris_cpu_physical_cores(void) {
    try {
        return std::max<int32_t>(1, (int32_t) detect_cpu_topology().physical_total);
    } catch (...) {
        return 1;
    }
}

iris_status iris_backend_init(const char * dir, const char * force_variant, char * desc, size_t cap) {
    try {
        std::lock_guard<std::mutex> lock(g_backend_mu);
        clear_error();
        if (g_backend_ready.load(std::memory_order_acquire)) {
            copy_out(g_backend_desc, desc, cap);
            return IRIS_OK;
        }
#if defined(_WIN32)
        // Suppress modal CRT abort/WER dialogs if ggml ever calls abort() inside this process.
        _set_abort_behavior(0, _WRITE_ABORT_MSG | _CALL_REPORTFAULT);
        // How long LLVM OpenMP's worker threads stay awake after their last piece of work, set
        // before libomp.dll initialises. Its own default (200 ms) keeps every core spinning for
        // 200 ms after each answer, which costs a laptop battery. 0 is far worse while writing:
        // ggml waits at an OpenMP barrier after every node of the graph, so with 0 each worker
        // goes to sleep and is woken again hundreds of times per token (measured on Windows 11,
        // 4 cores: 28 tok/s decode at 0, 150 tok/s at 1 ms and above, the same as at 200).
        // 1 ms is the smallest value on that plateau: long enough to span a barrier and the gap
        // between two tokens, short enough that an idle Iris burns nothing (measured). With the
        // model on a GPU the workers can spin up to 1 ms after each piece of host-side work:
        // not measured, the test VMs have no GPU.
        // Rates measured under another value are stale: raise `WarmupCache.formatVersion` with it.
        set_env_if_unset(L"KMP_BLOCKTIME", L"1");
#endif
        const char * force = (force_variant && *force_variant) ? force_variant : nullptr;
        if (force && !valid_variant_name(force)) {
            set_error("iris_backend_init: a CPU variant name is letters, digits and _ only");
            return IRIS_E_INVALID;
        }

        std::string variant = "cpu";
#if defined(IRIS_GGML_DL)
        LibDir libdir;
        if (!open_dir(dir, &libdir)) { return IRIS_E_UNAVAILABLE; }
        if (!preload_core(libdir)) { return IRIS_E_UNAVAILABLE; }
        // From here llama.dll and the ggml DLLs are loaded: hooks first, so loading logs route.
        llama_log_set(log_trampoline, nullptr);
        ggml_set_abort_callback(abort_trampoline);
        if (ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU) == nullptr &&
            !register_cpu_variant(libdir, force, &variant)) {
            return IRIS_E_UNAVAILABLE;
        }
        try_register_vulkan(libdir);
#else
        (void) dir;
        if (force) {
            set_error("iris_backend_init: this build has one CPU backend; CPU variants need GGML_BACKEND_DL");
            return IRIS_E_UNAVAILABLE;
        }
        llama_log_set(log_trampoline, nullptr);
        ggml_set_abort_callback(abort_trampoline);
#endif
        // A CPU backend is registered, so this never calls ggml_backend_load_all().
        if (ggml_backend_reg_count() == 0) {
            set_error("iris_backend_init: no CPU backend registered");
            return IRIS_E_UNAVAILABLE;
        }
        llama_backend_init();

        ggml_backend_dev_t dev = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU);
        if (!dev) {
            set_error("iris_backend_init: no CPU device");
            return IRIS_E_UNAVAILABLE;
        }
        ggml_backend_reg_t reg = ggml_backend_dev_backend_reg(dev);
        g_tp_new  = (threadpool_new_fn) ggml_backend_reg_get_proc_address(reg, "ggml_threadpool_new");
        g_tp_free = (threadpool_free_fn) ggml_backend_reg_get_proc_address(reg, "ggml_threadpool_free");
        if (!g_tp_new || !g_tp_free) { g_tp_new = nullptr; g_tp_free = nullptr; }

        const std::string features = features_of(reg);
        g_backend_desc = variant + ": " + features;
        if (g_gpu_info.available) {
            g_backend_desc += " | ";
            g_backend_desc += g_gpu_info.name;
            if (g_gpu_info.desc[0] != '\0') {
                g_backend_desc += " (";
                g_backend_desc += g_gpu_info.desc;
                g_backend_desc += ")";
            }
        }
        emit_logf(IRIS_LOG_INFO, "iris_llama: backend %s\n", g_backend_desc.c_str());
        copy_out(g_backend_desc, desc, cap);
        g_backend_ready.store(true, std::memory_order_release);
        return IRIS_OK;
    } catch (const std::bad_alloc &) {
        return nomem("iris_backend_init");
    } catch (...) {
        return internal("iris_backend_init");
    }
}

void iris_backend_gpu_info(iris_gpu_info * out) {
    if (!out) { return; }
    std::memset(out, 0, sizeof(*out));
    if (!g_backend_ready.load(std::memory_order_acquire)) { return; }
    std::lock_guard<std::mutex> lock(g_backend_mu);
    *out = g_gpu_info;
    if (g_gpu_dev) {
        try {
            size_t free_b = 0, total_b = 0;
            ggml_backend_dev_memory(g_gpu_dev, &free_b, &total_b);
            if (total_b > 0) {
                out->vram_free  = (uint64_t) free_b;
                out->vram_total = (uint64_t) total_b;
            }
        } catch (...) {
            // Keep cached values from iris_backend_init if a driver query throws.
        }
    }
}

void iris_backend_gpu_driver(char * out, size_t cap) {
    char id[17] = {0};
#if defined(IRIS_GGML_DL)
    if (g_backend_ready.load(std::memory_order_acquire)) {
        std::lock_guard<std::mutex> lock(g_backend_mu);
        const uint64_t n = g_gpu_dev ? gpu_driver_id() : 0;
        if (n) { std::snprintf(id, sizeof(id), "%016llx", (unsigned long long) n); }
    }
#endif
    copy_out(id, out, cap);
}

// ---- model ----

iris_status iris_model_load(const iris_model_params * params, iris_model ** out) {
    static const char * fn = "iris_model_load";
    if (out) { *out = nullptr; }
    if (!params || !out || !params->path || !*params->path) {
        set_error("%s: a model path and an out pointer are required", fn);
        return IRIS_E_INVALID;
    }
    if (!backend_ready(fn)) { return IRIS_E_UNAVAILABLE; }
    try {
        clear_error();
        iris_cancel * cancel = params->cancel;
        if (iris_cancel_fired(cancel)) {
            set_error("%s: cancelled", fn);
            return IRIS_CANCELLED;
        }
        llama_model_params mp = llama_model_default_params();
        const bool use_gpu = !params->vocab_only && params->n_gpu_layers != 0 && g_gpu_dev != nullptr;
        // CPU only: an empty device list (what `-dev none` does). Listing the CPU device here
        // would make the context create a second CPU backend beside its own.
        // GPU offload: pass only the selected hardware Vulkan device with SPLIT_MODE_NONE.
        ggml_backend_dev_t devices[2] = {use_gpu ? g_gpu_dev : nullptr, nullptr};
        llama_model_tensor_buft_override buft_overrides[2] = {{nullptr, nullptr}, {nullptr, nullptr}};
        mp.devices         = devices;
        mp.n_gpu_layers    = use_gpu ? params->n_gpu_layers : 0;
        if (use_gpu && params->host_per_layer_embd) {
            ggml_backend_dev_t cpu_dev = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU);
            ggml_backend_buffer_type_t cpu_buft = cpu_dev ? ggml_backend_dev_buffer_type(cpu_dev) : nullptr;
            if (cpu_buft) {
                buft_overrides[0] = {"per_layer_token_embd\\.weight", cpu_buft};
                mp.tensor_buft_overrides = buft_overrides;
            }
        }
        mp.split_mode      = LLAMA_SPLIT_MODE_NONE;
        mp.main_gpu        = 0;
        const bool try_direct_io = use_gpu && params->n_gpu_layers < 0 && !params->host_per_layer_embd;
        mp.load_mode       = try_direct_io ? LLAMA_LOAD_MODE_DIRECT_IO : LLAMA_LOAD_MODE_MMAP;
        mp.lazy_mode       = try_direct_io ? LLAMA_LAZY_MODE_OFF : LLAMA_LAZY_MODE_ON;
        mp.use_extra_bufts = params->repack;
        mp.vocab_only      = params->vocab_only;
        mp.check_tensors   = false;
        mp.progress_callback = [](float, void * user) -> bool {
            return !iris_cancel_fired(static_cast<const iris_cancel *>(user));
        };
        mp.progress_callback_user_data = cancel;

        llama_model * model = llama_model_load_from_file(params->path, mp);
        if (!model && try_direct_io && !iris_cancel_fired(cancel)) {
            emit_log(IRIS_LOG_INFO, "iris_llama: direct I/O load unavailable; retrying with mmap + lazy\n");
            mp.load_mode = LLAMA_LOAD_MODE_MMAP;
            mp.lazy_mode = LLAMA_LAZY_MODE_ON;
            model = llama_model_load_from_file(params->path, mp);
        }
        if (!model) {
            if (iris_cancel_fired(cancel)) {
                set_error("%s: cancelled", fn);
                return IRIS_CANCELLED;
            }
            set_error("%s: llama.cpp couldn't load the model file", fn);
            return IRIS_E_LOAD;
        }

        iris_model * m = new (std::nothrow) iris_model();
        if (!m) {
            llama_model_free(model);
            return nomem(fn);
        }
        m->model      = model;
        m->vocab      = llama_model_get_vocab(model);
        m->n_vocab    = llama_vocab_n_tokens(m->vocab);
        m->vocab_only = params->vocab_only;
        m->using_gpu  = use_gpu;

        iris_model_info & info = m->info;
        info.n_vocab     = m->n_vocab;
        info.n_ctx_train = llama_model_n_ctx_train(model);
        info.n_layer     = llama_model_n_layer(model);
        info.n_swa       = llama_model_n_swa(model);
        info.recurrent   = llama_model_is_recurrent(model);
        info.hybrid      = llama_model_is_hybrid(model);
        info.add_bos     = llama_vocab_get_add_bos(m->vocab);
        info.using_gpu   = use_gpu;
        if (use_gpu) {
            const int32_t max_layers = info.n_layer + 1;
            info.n_gpu_layers = params->n_gpu_layers < 0
                ? max_layers
                : std::min(params->n_gpu_layers, max_layers);
        } else {
            info.n_gpu_layers = 0;
        }
        if (llama_model_meta_val_str(model, "general.architecture", info.arch, sizeof(info.arch)) < 0) {
            info.arch[0] = '\0';
        }
        info.default_top_k = 40;
        {
            char buf[32] = {0};
            const char * key = llama_model_meta_key_str(LLAMA_MODEL_META_KEY_SAMPLING_TOP_K);
            if (key && llama_model_meta_val_str(model, key, buf, sizeof(buf)) > 0) {
                char * end = nullptr;
                errno = 0;
                const long k = std::strtol(buf, &end, 10);
                if (errno == 0 && end != buf && *end == '\0' && k > 0 && k <= m->n_vocab) { info.default_top_k = (int32_t) k; }
            }
        }
        if (const char * tmpl = llama_model_chat_template(model, nullptr)) {
            iris_sha256(tmpl, std::strlen(tmpl), info.template_sha256);
        }
        *out = m;
        return IRIS_OK;
    } catch (const std::bad_alloc &) {
        return nomem(fn);
    } catch (...) {
        return internal(fn);
    }
}

void iris_model_get_info(const iris_model * m, iris_model_info * out) {
    if (!out) { return; }
    if (!m) { std::memset(out, 0, sizeof(*out)); return; }
    *out = m->info;
}

iris_status iris_model_load_addon(iris_model * m, const char * path) {
    static const char * fn = "iris_model_load_addon";
    if (!m || !m->model || m->vocab_only || !path || !*path) {
        set_error("%s: a loaded model and a path are required", fn);
        return IRIS_E_INVALID;
    }
    if (m->addon || m->had_session) {
        set_error("%s: the model has an add-on or a session already", fn);
        return IRIS_E_STATE;
    }
    try {
        clear_error();
        // On a processor whose weights are stored another way for speed, llama.cpp warns for each of an
        // add-on's hundreds of matrices that it goes in plain memory: true, meant, and a page of log.
        struct Quiet {
            Quiet() { t_log_min = IRIS_LOG_ERROR; }
            ~Quiet() { t_log_min = IRIS_LOG_DEBUG; }
        } quiet;
        m->addon = llama_adapter_lora_init(m->model, path);
        if (!m->addon) {
            set_error("%s: llama.cpp couldn't read the add-on, or it's for another model", fn);
            return IRIS_E_LOAD;
        }
        return IRIS_OK;
    } catch (const std::bad_alloc &) {
        return nomem(fn);
    } catch (...) {
        return internal(fn);
    }
}

bool iris_model_has_addon(const iris_model * m) { return m && m->addon; }

void iris_model_free(iris_model * m) {
    if (!m) { return; }
    try {
        if (m->model) { llama_model_free(m->model); }
    } catch (...) {
    }
    delete m;
}

int32_t iris_tokenize(const iris_model * m, const char * utf8, int32_t n_bytes, bool add_special,
                      bool parse_special, iris_token * out, int32_t cap) {
    static const char * fn = "iris_tokenize";
    if (!m || n_bytes < 0 || (!utf8 && n_bytes > 0) || cap < 0 || (!out && cap > 0)) {
        set_error("%s: invalid arguments", fn);
        return INT32_MIN;
    }
    try {
        const int32_t r = llama_tokenize(m->vocab, utf8 ? utf8 : "", n_bytes, out, cap, add_special, parse_special);
        if (r == INT32_MIN) { set_error("%s: the text is too long to tokenize", fn); }
        return r;
    } catch (...) {
        set_error("%s: internal error (exception)", fn);
        return INT32_MIN;
    }
}

int32_t iris_token_bytes(const iris_model * m, iris_token t, char * buf, int32_t cap) {
    static const char * fn = "iris_token_bytes";
    if (!m || t < 0 || t >= m->n_vocab || cap < 0 || (!buf && cap > 0)) {
        set_error("%s: invalid model or token", fn);
        return INT32_MIN;
    }
    try {
        char dummy[1];
        return llama_token_to_piece(m->vocab, t, buf ? buf : dummy, cap, 0, false);
    } catch (...) {
        set_error("%s: internal error (exception)", fn);
        return INT32_MIN;
    }
}

bool iris_token_is_eog(const iris_model * m, iris_token t) {
    if (!m || t < 0 || t >= m->n_vocab) { return false; }
    try { return llama_vocab_is_eog(m->vocab, t); } catch (...) { return false; }
}

bool iris_token_is_control(const iris_model * m, iris_token t) {
    if (!m || t < 0 || t >= m->n_vocab) { return false; }
    try { return llama_vocab_is_control(m->vocab, t); } catch (...) { return false; }
}

// ---- session ----

iris_status iris_session_new(iris_model * m, const iris_session_params * p, iris_session ** out) {
    static const char * fn = "iris_session_new";
    if (out) { *out = nullptr; }
    if (!m || !p || !out) {
        set_error("%s: a model, params and an out pointer are required", fn);
        return IRIS_E_INVALID;
    }
    if (!backend_ready(fn)) { return IRIS_E_UNAVAILABLE; }
    if (m->vocab_only) {
        set_error("%s: the model was loaded vocab_only", fn);
        return IRIS_E_INVALID;
    }
    if (p->n_ctx < 16 || p->n_ctx > (1u << 20) || p->n_ubatch < 1 || p->n_ubatch > p->n_ctx ||
        p->n_outputs_max < 1 || p->n_outputs_max > p->n_ubatch ||
        (p->kv_type != IRIS_KV_F16 && p->kv_type != IRIS_KV_Q8_0) || p->n_rs_seq > 1024 ||
        (p->n_rs_seq > 0 && p->n_ubatch < p->n_rs_seq + 2) ||
        p->n_prefix_slots > kMaxPrefixSlots) {
        set_error("%s: invalid session parameters (need 16 <= n_ctx, 1 <= n_outputs_max <= n_ubatch <= n_ctx, "
                  "a known kv_type, n_ubatch >= n_rs_seq + 2, n_prefix_slots <= 16)", fn);
        return IRIS_E_INVALID;
    }
    iris_session * s = nullptr;
    const iris_status st = session_guard(nullptr, fn, [&]() -> iris_status {
        clear_error();
        s = new iris_session();
        m->had_session    = true;
        s->model          = m;
        s->vocab          = m->vocab;
        s->n_vocab        = m->n_vocab;
        s->n_ctx          = p->n_ctx;
        s->n_ubatch       = p->n_ubatch;
        s->n_outputs_max  = p->n_outputs_max;
        s->n_prefix_slots = p->n_prefix_slots;
        s->slot_addon.assign((size_t) p->n_prefix_slots + 1, false);
        s->keep_logits    = p->keep_logits;

        const CpuTopology topo = detect_cpu_topology();
        const bool full_gpu = m->using_gpu && m->info.n_gpu_layers >= m->info.n_layer;
        int n_threads        = 0;
        int n_threads_batch  = 0;
        bool use_pcore_mask  = false;
        bool use_hybrid4_mask = false;
        const int forced_threads = env_threads();
        if (forced_threads) {
            n_threads = n_threads_batch = forced_threads;
        } else if (full_gpu) {
            // Full GPU offload: avoid waking 8-16 host threads for tiny host-side ops.
            const int default_gpu_t = std::max(1, std::min(topo.perf_cores, 4));
            n_threads       = p->n_threads > 0 ? p->n_threads : default_gpu_t;
            n_threads_batch = p->n_threads_batch > 0 ? p->n_threads_batch : default_gpu_t;
        } else {
            // CPU / partial offload:
            // - Decode is memory-bandwidth bound and barrier-sensitive: on hybrid CPUs with >=4 P-cores,
            //   strictly pin decode to P-cores so E-core stragglers never stall every layer;
            //   on 2P+E laptops, pin 4 threads to both P-cores + 2 fastest E-cores so Windows never
            //   migrates decode onto E/LP-E cores only; on <=4-core homogeneous CPUs, use all physical
            //   cores at NORMAL priority (leaving 1 core idle throws away 25% of a 4-core PC); on larger
            //   homogeneous CPUs, cap decode at 8 cores.
            // - Prefill is compute bound: use all physical cores (P + E, capped at 16).
            int auto_decode = topo.physical_total;
            if (topo.hybrid) {
                if (topo.perf_cores >= 4) {
                    auto_decode    = topo.perf_cores;
                    use_pcore_mask = topo.has_pcore_mask;
                } else {
                    auto_decode      = std::min(topo.physical_total, std::max(4, topo.perf_cores * 2));
                    use_hybrid4_mask = topo.has_hybrid4_mask && topo.hybrid4_threads == auto_decode;
                }
            } else if (topo.physical_total > 8) {
                auto_decode = 8;
            }
            const int auto_batch = std::max(1, std::min(topo.physical_total, 16));
            n_threads       = p->n_threads > 0 ? p->n_threads : std::max(1, auto_decode);
            n_threads_batch = p->n_threads_batch > 0 ? p->n_threads_batch : std::max(n_threads, auto_batch);
            if (p->n_threads > 0) {
                use_pcore_mask   = false;
                use_hybrid4_mask = false;
            }
        }

        int32_t n_sup = 0;
        const llama_token * sup = llama_vocab_get_suppress_tokens(s->vocab, &n_sup);
        for (int32_t i = 0; sup && i < n_sup; i++) {
            if (sup[i] >= 0 && sup[i] < s->n_vocab) { s->suppress.push_back(sup[i]); }
        }

        llama_context_params cp = llama_context_default_params();
        // When persistent prefix slots are enabled, use unified KV across sequences 0..n_prefix_slots
        // and add per-slot KV headroom so resident prefixes never crowd out a full `n_ctx` request.
        cp.n_ctx                 = p->n_ctx + p->n_prefix_slots * kSlotPrefixTokensBudget;
        cp.n_batch               = p->n_ubatch;
        cp.n_ubatch              = p->n_ubatch;
        cp.n_seq_max             = 1u + p->n_prefix_slots;
        cp.n_rs_seq              = p->n_rs_seq;
        cp.n_outputs_max         = p->n_outputs_max;
        cp.n_outputs_max_per_seq = p->n_outputs_max;
        cp.n_threads             = n_threads;
        cp.n_threads_batch       = n_threads_batch;
        cp.flash_attn_type       = p->kv_type == IRIS_KV_Q8_0
            ? LLAMA_FLASH_ATTN_TYPE_ENABLED
            : LLAMA_FLASH_ATTN_TYPE_AUTO;
        cp.type_k                = p->kv_type == IRIS_KV_Q8_0 ? GGML_TYPE_Q8_0 : GGML_TYPE_F16;
        cp.type_v                = cp.type_k;
        cp.abort_callback        = abort_callback;
        cp.abort_callback_data   = s;
        cp.embeddings            = false;
        cp.offload_kqv           = m->using_gpu && p->offload_kqv;
        cp.op_offload            = m->using_gpu;
        cp.no_perf               = true;
        cp.swa_full              = p->swa_full;
        cp.kv_unified            = p->n_prefix_slots > 0;

        llama_sampler_seq_config sampler_cfg{};
        iris_session::BackendSamplerMode init_mode = iris_session::kBackendNone;
        if (!p->keep_logits && wants_backend_sampling(m)) {
            llama_sampler * greedy_chain = llama_sampler_chain_init(llama_sampler_chain_default_params());
            llama_sampler * greedy = greedy_chain ? llama_sampler_init_greedy() : nullptr;
            if (greedy_chain && greedy) {
                llama_sampler_chain_add(greedy_chain, greedy);
                s->backend_greedy = greedy_chain;
            } else if (greedy_chain) {
                llama_sampler_free(greedy_chain);
            }
            const int32_t k_cand = std::min<int32_t>(s->n_vocab, kBackendTopKCandidates);
            if (k_cand >= 2) {
                llama_sampler * topk_chain = llama_sampler_chain_init(llama_sampler_chain_default_params());
                llama_sampler * topk = topk_chain ? llama_sampler_init_top_k(k_cand) : nullptr;
                if (topk_chain && topk) {
                    llama_sampler_chain_add(topk_chain, topk);
                    s->backend_topk = topk_chain;
                } else if (topk_chain) {
                    llama_sampler_free(topk_chain);
                }
            }
            llama_sampler * init_smpl = s->suppress.empty() ? s->backend_greedy
                : (s->suppress.size() <= kBackendTopKMaxBiases ? s->backend_topk : nullptr);
            if (init_smpl) { s->backend_installed = llama_sampler_clone(init_smpl); }
            if (s->backend_installed) {
                init_mode = init_smpl == s->backend_greedy ? iris_session::kBackendGreedy : iris_session::kBackendTopK;
                sampler_cfg.seq_id  = 0;
                sampler_cfg.sampler = s->backend_installed;
                cp.samplers         = &sampler_cfg;
                cp.n_samplers       = 1;
            }
        }

        s->ctx = llama_init_from_model(m->model, cp);
        if (!s->ctx && cp.samplers != nullptr) {
            emit_log(IRIS_LOG_INFO, "iris_llama: backend sampler init declined; retrying with host sampling\n");
            cp.samplers   = nullptr;
            cp.n_samplers = 0;
            for (llama_sampler ** b : {&s->backend_greedy, &s->backend_topk, &s->backend_installed}) {
                if (*b) { llama_sampler_free(*b); *b = nullptr; }
            }
            s->ctx = llama_init_from_model(m->model, cp);
        }
        if (!s->ctx) {
            set_error("%s: llama.cpp couldn't create the context (memory, or an unsupported KV type)", fn);
            return IRIS_E_NOMEM;
        }
        if (cp.samplers != nullptr) {
            s->backend_greedy_supported = (s->backend_greedy != nullptr);
            s->backend_topk_supported   = (s->backend_topk != nullptr);
            s->backend_mode = init_mode;
        }
        s->on_device_ckpt = m->using_gpu;
        s->mem = llama_get_memory(s->ctx);

        const bool low_core_cpu = !full_gpu && topo.physical_total <= 4;
        if (g_tp_new) {
            struct ggml_threadpool_params tpp = ggml_threadpool_params_default(n_threads);
            if (full_gpu) {
                tpp.poll = 0;   // don't spin host threads while Vulkan computes
            } else if (low_core_cpu) {
                // On <=4 physical-core CPUs, stay at NORMAL priority so GPUI Tab/click/cancel never
                // starve, with a light spin-poll (25 vs ggml's default 50) to avoid millisecond-scale
                // Windows condvar wakeups on every layer barrier.
                tpp.prio = GGML_SCHED_PRIO_NORMAL;
                tpp.poll = 25;
            } else {
                tpp.prio = GGML_SCHED_PRIO_MEDIUM;   // Above Normal: avoid background OS jitter mid-decode
                if (use_pcore_mask) {
                    std::memcpy(tpp.cpumask, topo.pcore_cpumask, sizeof(tpp.cpumask));
                    tpp.strict_cpu = true;
                } else if (use_hybrid4_mask) {
                    std::memcpy(tpp.cpumask, topo.hybrid4_cpumask, sizeof(tpp.cpumask));
                    tpp.strict_cpu = true;
                }
            }
            s->tp = g_tp_new(&tpp);
            const bool need_separate_batch_tp = (n_threads_batch != n_threads) || use_pcore_mask || use_hybrid4_mask;
            if (s->tp && need_separate_batch_tp) {
                struct ggml_threadpool_params tpb = ggml_threadpool_params_default(n_threads_batch);
                if (full_gpu) {
                    tpb.poll = 0;
                } else if (low_core_cpu) {
                    tpb.prio = GGML_SCHED_PRIO_NORMAL;
                    tpb.poll = 25;
                } else {
                    tpb.prio = GGML_SCHED_PRIO_MEDIUM;
                }
                s->tp_batch = g_tp_new(&tpb);
            } else {
                s->tp_batch = s->tp;
            }
            if (s->tp && s->tp_batch) {
                s->n_threads       = n_threads;
                s->n_threads_batch = n_threads_batch;
                llama_attach_threadpool(s->ctx, s->tp, s->tp_batch);
                if (!full_gpu && s->tp != s->tp_batch) {
                    s->small_verify_tp_max = topo.hybrid ? 16 : (low_core_cpu ? 8 : 0);
                }
            } else {
                emit_log(IRIS_LOG_WARN, "iris_llama: couldn't create a thread pool; ggml will make its own\n");
            }
        }
        emit_logf(IRIS_LOG_INFO, "iris_llama: threads decode=%d batch=%d%s%s\n",
                  n_threads, n_threads_batch,
                  topo.hybrid ? " (hybrid)" : "",
                  use_pcore_mask ? " (strict p-core mask)" : (use_hybrid4_mask ? " (strict 2P+E mask)" : ""));

        s->batch    = llama_batch_init((int32_t) p->n_ubatch, 0, 1);
        s->batch_ok = s->batch.token != nullptr;
        if (!s->batch_ok) { return nomem(fn); }
        s->row.resize((size_t) s->n_vocab);

        s->n_rs_seq = llama_n_rs_seq(s->ctx);   // silently clamped to 0 for archs without rollback
        const llama_model * lm = m->model;
        if (!s->mem || llama_model_has_encoder(lm) || llama_model_is_diffusion(lm)) {
            s->rollback = IRIS_ROLLBACK_UNSUPPORTED;
        } else if (llama_model_is_recurrent(lm) || llama_model_is_hybrid(lm)) {
            s->rollback = s->n_rs_seq > 0 ? IRIS_ROLLBACK_RS : IRIS_ROLLBACK_CHECKPOINT;
        } else {
            s->rollback = IRIS_ROLLBACK_ATTN;
            // Test knob: take the checkpoint + replay path on an attention model, to exercise it
            // where no hybrid model is at hand. Never needed in production.
            if (env_string("IRIS_LLAMA_ROLLBACK") == "checkpoint") { s->rollback = IRIS_ROLLBACK_CHECKPOINT; }
        }
        return IRIS_OK;
    });
    if (st != IRIS_OK) {
        try { free_session(s); } catch (...) {}
        return st;
    }
    *out = s;
    return IRIS_OK;
}

void iris_session_free(iris_session * s) {
    try { free_session(s); } catch (...) {}
}

int32_t iris_session_n_past(const iris_session * s) { return s ? s->n_past : -1; }

bool iris_session_is_dirty(const iris_session * s) { return s ? s->dirty : true; }

int32_t iris_session_rollback_kind(const iris_session * s) { return s ? s->rollback : IRIS_ROLLBACK_UNSUPPORTED; }

void iris_session_request_shutdown(iris_session * s) {
    if (s) { s->shutdown.store(true, std::memory_order_relaxed); }
}

iris_status iris_session_clear(iris_session * s) {
    static const char * fn = "iris_session_clear";
    if (!s) { set_error("%s: no session", fn); return IRIS_E_INVALID; }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        clear_active_seq(s);
        return IRIS_OK;
    });
}

iris_status iris_session_use_addon(iris_session * s, bool on) {
    static const char * fn = "iris_session_use_addon";
    if (!s) { set_error("%s: no session", fn); return IRIS_E_INVALID; }
    if (on && !s->model->addon) { set_error("%s: the model has no add-on", fn); return IRIS_E_STATE; }
    if (on == s->addon_on) { return IRIS_OK; }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        s->addon_on = on;
        clear_active_seq(s);
        return IRIS_OK;
    });
}

bool iris_session_uses_addon(const iris_session * s) { return s && s->addon_on; }

iris_status iris_session_trim(iris_session * s, int32_t n_keep) {
    static const char * fn = "iris_session_trim";
    if (!s || n_keep < 0) { set_error("%s: invalid arguments", fn); return IRIS_E_INVALID; }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        if (s->dirty || s->rollback != IRIS_ROLLBACK_ATTN || n_keep > s->n_past) {
            set_error("%s: session cannot be trimmed in place", fn);
            return IRIS_E_STATE;
        }
        s->kept_rows = 0;
        if (n_keep == s->n_past) { return IRIS_OK; }
        if (n_keep == 0) {
            clear_active_seq(s);
            return IRIS_OK;
        }
        if (!llama_memory_seq_rm(s->mem, 0, n_keep, -1) || llama_memory_seq_pos_max(s->mem, 0) != n_keep - 1) {
            s->dirty = true;
            set_error("%s: llama.cpp refused to trim the sequence", fn);
            return IRIS_E_STATE;
        }
        s->n_past = n_keep;
        return IRIS_OK;
    });
}

int32_t iris_session_prefix_slots(const iris_session * s) {
    return s ? (int32_t) s->n_prefix_slots : 0;
}

iris_status iris_session_slot_save(iris_session * s, int32_t slot) {
    static const char * fn = "iris_session_slot_save";
    if (!s || slot < 1 || (uint32_t) slot > s->n_prefix_slots) {
        set_error("%s: invalid session or slot", fn);
        return IRIS_E_INVALID;
    }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        if (s->dirty || s->n_past <= 0 || (uint32_t) s->n_past > kSlotPrefixTokensBudget || !s->mem) {
            set_error("%s: active sequence cannot be pinned into a prefix slot", fn);
            return IRIS_E_STATE;
        }
        if (llama_memory_seq_pos_max(s->mem, 0) != s->n_past - 1 ||
            (s->rollback == IRIS_ROLLBACK_ATTN && llama_memory_seq_pos_min(s->mem, 0) != 0)) {
            set_error("%s: active sequence is incomplete for prefix slot pinning", fn);
            return IRIS_E_STATE;
        }
        const llama_seq_id dst = (llama_seq_id) slot;
        llama_memory_seq_rm(s->mem, dst, -1, -1);
        llama_memory_seq_cp(s->mem, 0, dst, -1, -1);
        if (llama_memory_seq_pos_max(s->mem, dst) != s->n_past - 1 ||
            (s->rollback == IRIS_ROLLBACK_ATTN && llama_memory_seq_pos_min(s->mem, dst) != 0)) {
            llama_memory_seq_rm(s->mem, dst, -1, -1);
            set_error("%s: llama.cpp couldn't copy the prefix into slot %d", fn, slot);
            return IRIS_E_STATE;
        }
        s->slot_addon[(size_t) slot] = s->addon_on;
        return IRIS_OK;
    });
}

iris_status iris_session_slot_load(iris_session * s, int32_t slot, int32_t n_past) {
    static const char * fn = "iris_session_slot_load";
    if (!s || slot < 1 || (uint32_t) slot > s->n_prefix_slots || n_past <= 0 || (uint32_t) n_past > s->n_ctx) {
        set_error("%s: invalid session, slot or n_past", fn);
        return IRIS_E_INVALID;
    }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        clear_active_seq(s);
        if (!s->mem) {
            set_error("%s: session has no memory", fn);
            return IRIS_E_STATE;
        }
        if (s->slot_addon[(size_t) slot] != s->addon_on) {
            set_error("%s: slot %d was read %s the add-on", fn, slot, s->addon_on ? "without" : "with");
            return IRIS_E_STATE;
        }
        const llama_seq_id src = (llama_seq_id) slot;
        if (llama_memory_seq_pos_max(s->mem, src) != n_past - 1 ||
            (s->rollback == IRIS_ROLLBACK_ATTN && llama_memory_seq_pos_min(s->mem, src) != 0)) {
            set_error("%s: slot %d doesn't hold %d tokens", fn, slot, n_past);
            return IRIS_E_STATE;
        }
        llama_memory_seq_cp(s->mem, src, 0, -1, -1);
        if (llama_memory_seq_pos_max(s->mem, 0) != n_past - 1 ||
            (s->rollback == IRIS_ROLLBACK_ATTN && llama_memory_seq_pos_min(s->mem, 0) != 0)) {
            clear_active_seq(s);
            set_error("%s: llama.cpp couldn't restore slot %d", fn, slot);
            return IRIS_E_STATE;
        }
        s->n_past = n_past;
        s->dirty = false;
        s->kept_rows = 0;
        return IRIS_OK;
    });
}

iris_status iris_session_slot_clear(iris_session * s, int32_t slot) {
    static const char * fn = "iris_session_slot_clear";
    if (!s || slot < 1 || (uint32_t) slot > s->n_prefix_slots) {
        set_error("%s: invalid session or slot", fn);
        return IRIS_E_INVALID;
    }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        if (s->mem) { llama_memory_seq_rm(s->mem, (llama_seq_id) slot, -1, -1); }
        return IRIS_OK;
    });
}

size_t iris_session_slot_snapshot_size(iris_session * s, int32_t slot) {
    if (!s || slot < 1 || (uint32_t) slot > s->n_prefix_slots) {
        set_error("iris_session_slot_snapshot_size: invalid session or slot");
        return 0;
    }
    try {
        return llama_state_seq_get_size(s->ctx, (llama_seq_id) slot);
    } catch (...) {
        set_error("iris_session_slot_snapshot_size: internal error (exception)");
        return 0;
    }
}

iris_status iris_session_slot_snapshot(iris_session * s, int32_t slot, uint8_t * dst, size_t cap, size_t * written) {
    static const char * fn = "iris_session_slot_snapshot";
    if (written) { *written = 0; }
    if (!s || slot < 1 || (uint32_t) slot > s->n_prefix_slots || !dst || !written) {
        set_error("%s: invalid arguments", fn);
        return IRIS_E_INVALID;
    }
    try {
        clear_error();
        const llama_seq_id seq = (llama_seq_id) slot;
        const size_t need = llama_state_seq_get_size(s->ctx, seq);
        if (need == 0 || cap < need) {
            set_error("%s: the buffer holds %zu bytes, slot %d needs %zu", fn, cap, slot, need);
            return IRIS_E_INVALID;
        }
        const size_t w = llama_state_seq_get_data(s->ctx, dst, cap, seq);
        if (w == 0) { set_error("%s: llama.cpp couldn't write slot %d state", fn, slot); return IRIS_E_STATE; }
        *written = w;
        return IRIS_OK;
    } catch (const std::bad_alloc &) {
        return nomem(fn);
    } catch (...) {
        return internal(fn);
    }
}

iris_status iris_session_warmup(iris_session * s, iris_cancel * cancel, iris_rates * out) {
    static const char * fn = "iris_session_warmup";
    if (!s) { set_error("%s: no session", fn); return IRIS_E_INVALID; }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        ActiveCancel active(s, cancel);
        clear_active_seq(s);
        if (stop_requested(s, cancel)) { return cancelled_before(s, fn); }

        // Any real token works; BOS when the vocabulary has one.
        llama_token tok = llama_vocab_bos(s->vocab);
        if (!valid_token(s, tok)) { tok = 0; }
        const int32_t n_steps        = 4;
        const int32_t target_prompt  = s->model->using_gpu ? 256 : 64;
        const int32_t n_prompt       = std::min<int32_t>(target_prompt, std::max<int32_t>(1, (int32_t) s->n_ctx - n_steps));
        std::vector<llama_token> toks((size_t) n_prompt, tok);

        // On GPU, run an untimed prime pass across all three pipeline shapes (prefill, 1-token
        // decode, multi-output verify) BEFORE starting the rate timer so cold SPIR-V shader
        // compilation never depresses measured `prefill_tok_s` and collapses PLD `maxDraft`.
        if (s->model->using_gpu) {
            const int32_t n_prime = std::min<int32_t>(32, std::max<int32_t>(1, (int32_t) s->n_ctx - 2));
            iris_status pst = prefill_chunks(s, toks.data(), n_prime, cancel, true, fn);
            if (pst != IRIS_OK) { return pst; }
            if (s->n_past + 1 <= (int32_t) s->n_ctx && !stop_requested(s, cancel)) {
                fill_batch(s, 1, s->n_past, &tok, 1, nullptr, true, true);
                pst = decode(s, fn);
                if (pst != IRIS_OK) { return pst; }
                s->n_past += 1;
            }
            if (!stop_requested(s, cancel)) {
                const int32_t avail = (int32_t) s->n_ctx - s->n_past;
                const int32_t n_verify = std::min<int32_t>(
                    8, std::min<int32_t>((int32_t) s->n_outputs_max, std::min<int32_t>(avail, n_prompt)));
                if (n_verify >= 2) {
                    fill_batch(s, n_verify, s->n_past, toks.data(), n_verify, nullptr, true, true);
                    pst = decode(s, fn);
                    if (pst != IRIS_OK) { return pst; }
                    s->n_past += n_verify;
                }
            }
            clear_active_seq(s);
            if (stop_requested(s, cancel)) { return cancelled_before(s, fn); }
        }

        using clock = std::chrono::steady_clock;
        const auto t0 = clock::now();
        iris_status st = prefill_chunks(s, toks.data(), n_prompt, cancel, true, fn);
        if (st != IRIS_OK) { return st; }
        const auto t1 = clock::now();
        for (int32_t i = 0; i < n_steps; i++) {
            if (stop_requested(s, cancel)) { return cancelled_before(s, fn); }
            fill_batch(s, 1, s->n_past, &tok, 1, nullptr, true, true);
            st = decode(s, fn);
            if (st != IRIS_OK) { return st; }
            s->n_past += 1;
        }
        const auto t2 = clock::now();

        clear_active_seq(s);
        if (out) {
            const double tp = std::chrono::duration<double>(t1 - t0).count();
            const double td = std::chrono::duration<double>(t2 - t1).count();
            out->prefill_tok_s = tp > 0 ? n_prompt / tp : 0.0;
            out->decode_tok_s  = td > 0 ? n_steps / td : 0.0;
        }
        return IRIS_OK;
    });
}

namespace {

// One of `iris_session_prepare`'s shapes. After a held_back one, `s` goes on picking that way.
iris_status run_shape(iris_session * s, const iris_shape & w, iris_cancel * cancel) {
    llama_token tok = llama_vocab_bos(s->vocab);
    if (!valid_token(s, tok)) { tok = 0; }
    iris_status st = w.goes_on ? IRIS_OK : iris_session_clear(s);
    if (st == IRIS_OK && w.held_back) {
        const iris_bias held = {tok, -1.0f};
        iris_sampling p{};
        p.top_p    = 1.0f;
        p.biases   = &held;
        p.n_biases = 1;
        st = iris_session_set_sampling(s, &p);
    }
    const std::vector<llama_token> toks((size_t) std::max(w.read, w.guess), tok);
    llama_token next = 0;
    if (st == IRIS_OK) { st = iris_session_prefill(s, toks.data(), w.read, cancel, &next); }
    if (st == IRIS_OK && w.guess > 0) {
        std::vector<llama_token> written((size_t) w.guess + 1);
        int32_t accepted = 0;
        st = iris_session_verify(s, tok, toks.data(), w.guess, cancel, written.data(), &accepted);
    }
    return st;
}

} // namespace

iris_status iris_session_prepare(iris_session * s, const iris_session_params * helper,
                                 const iris_shape * shapes, int32_t n, int32_t at_once,
                                 iris_cancel * cancel, int32_t * left) {
    static const char * fn = "iris_session_prepare";
    if (left) { *left = std::max(0, n); }
    if (!s || !helper || !left || n < 0 || (n > 0 && !shapes)) {
        set_error("%s: invalid arguments", fn);
        return IRIS_E_INVALID;
    }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        // Where each shape's group ends (it and those that go on from it), and the room it needs: a
        // replayed guess never takes more than the guess and the word in front of it.
        std::vector<int32_t> group_end((size_t) n), room((size_t) n);
        for (int32_t i = 0; i < n; i++) {
            const iris_shape & w = shapes[i];
            room[(size_t) i] = w.read + w.guess + 1 + (w.goes_on && i > 0 ? room[(size_t) i - 1] : 0);
            if (w.read < 1 || w.guess < 0 || w.guess >= (int32_t) s->n_outputs_max || (w.goes_on && i == 0) ||
                room[(size_t) i] > (int32_t) s->n_ctx) {
                set_error("%s: a shape this session has no room for", fn);
                return IRIS_E_INVALID;
            }
        }
        for (int32_t i = n - 1; i >= 0; i--) {
            group_end[(size_t) i] = i + 1 < n && shapes[i + 1].goes_on ? group_end[(size_t) i + 1] : i + 1;
        }
        if (stop_requested(s, cancel)) { return cancelled_before(s, fn); }

        std::mutex        mu;                    // what follows, up to `work`
        std::vector<bool> taken((size_t) n, false);
        iris_status       worst     = IRIS_OK;
        char              why[256]  = {0};       // its message, from the thread it happened on
        int32_t           done      = 0;
        std::string       times;                 // how long each took, and on which session (0: `s`)
        const auto work = [&](iris_session * on, int32_t number) {
            const bool is_helper = number > 0;
            for (;;) {
                int32_t mine = -1;
                {
                    std::lock_guard<std::mutex> lock(mu);
                    // `s` goes from the front, a helper from the back: two that need the same program
                    // wait for each other. held_back ones only once a helper has nothing else to do,
                    // because everything it ran after one would be picked that way too.
                    for (int32_t k = 0; worst == IRIS_OK && mine < 0 && k < (is_helper ? 2 * n : n); k++) {
                        const int32_t i = is_helper ? n - 1 - k % n : k;
                        const iris_shape & w = shapes[i];
                        const bool fits = is_helper
                            ? group_end[(size_t) i] == i + 1 && w.held_back == (k >= n) &&
                                  w.read <= (int32_t) on->n_ubatch && w.guess < (int32_t) on->n_outputs_max &&
                                  room[(size_t) i] <= (int32_t) on->n_ctx
                            : !w.held_back;
                        if (!w.goes_on && !taken[(size_t) i] && fits) { mine = i; }
                    }
                    if (mine < 0) { return; }
                    taken[(size_t) mine] = true;
                }
                iris_status st = IRIS_OK;
                int32_t i = mine;
                std::string took;
                while (st == IRIS_OK && i < group_end[(size_t) mine]) {
                    const auto began = std::chrono::steady_clock::now();
                    st = session_guard(on, fn, [&] { return run_shape(on, shapes[i], cancel); });
                    char one[64];
                    std::snprintf(one, sizeof(one), " %s%d+%d%s@%d %.1f", shapes[i].goes_on ? "." : "",
                                  (int) shapes[i].read, (int) shapes[i].guess, shapes[i].held_back ? "h" : "", (int) number,
                                  std::chrono::duration<double>(std::chrono::steady_clock::now() - began).count());
                    took += one;
                    if (st == IRIS_OK) { i++; }
                }
                std::lock_guard<std::mutex> lock(mu);
                times += took;
                done += i - mine;
                if (st != IRIS_OK && worst == IRIS_OK) {
                    worst = st;
                    std::snprintf(why, sizeof(why), "%s", iris_last_error());
                }
            }
        };

        // Helpers are made and freed on this thread; only their decodes run beside it. llama.cpp lets
        // sessions of one model decode at the same time (its tests/test-thread-safety.cpp), and its
        // Vulkan part builds outside its lock, so each builds what the others aren't building.
        struct Helpers {
            std::vector<iris_session *> sessions;
            std::vector<std::thread>    threads;
            void join() {
                for (std::thread & t : threads) { t.join(); }
                threads.clear();
            }
            ~Helpers() {
                join();
                for (iris_session * h : sessions) { iris_session_free(h); }
            }
        } helpers;
        const size_t want = (size_t) std::max(1, at_once - 1);   // one at a time still needs one: held_back
        helpers.sessions.reserve(want);
        helpers.threads.reserve(want);
        while (helpers.sessions.size() < want && !stop_requested(s, cancel)) {
            iris_session * h = nullptr;
            if (iris_session_new(s->model, helper, &h) != IRIS_OK) { break; }
            h->addon_on = s->addon_on;
            helpers.sessions.push_back(h);
        }
        for (iris_session * h : helpers.sessions) {
            if (at_once > 1) { helpers.threads.emplace_back(work, h, (int32_t) helpers.threads.size() + 1); }
        }
        work(s, 0);
        helpers.join();
        if (at_once <= 1 && !helpers.sessions.empty()) { work(helpers.sessions[0], 1); }
        // Read+guess@session and seconds: the first start's wait is in here.
        emit_log(IRIS_LOG_WARN, ("iris_llama: prepared, in seconds:" + times + "\n").c_str());
        for (int32_t i = 0; i < n && worst == IRIS_OK && helpers.sessions.empty(); i++) {
            if (shapes[i].held_back) { done++; }   // nothing to run it on
        }
        *left = n - done;
        if (worst != IRIS_OK) {
            set_error("%s", why);
            return worst;
        }
        return iris_session_clear(s);
    });
}

iris_status iris_session_set_sampling(iris_session * s, const iris_sampling * p) {
    static const char * fn = "iris_session_set_sampling";
    if (!s || !p || std::isnan(p->temperature) || std::isnan(p->top_p) || std::isnan(p->min_p) ||
        p->n_biases < 0 || (p->n_biases > 0 && !p->biases)) {
        set_error("%s: invalid sampling parameters", fn);
        return IRIS_E_INVALID;
    }
    // Not a decode: a failure here leaves the sequence as it was.
    try {
        clear_error();
        // As MLX's TokenLogitBias: drop out-of-range, non-finite and zero entries, sort by token
        // (stable, so duplicates sum in the caller's order), merge duplicates by summing, then drop
        // sums that became non-finite or zero.
        std::vector<llama_logit_bias> valid;
        valid.reserve((size_t) p->n_biases);
        for (int32_t i = 0; i < p->n_biases; i++) {
            const iris_bias & b = p->biases[i];
            if (b.token >= 0 && b.token < s->n_vocab && std::isfinite(b.bias) && b.bias != 0.0f) {
                valid.push_back({b.token, b.bias});
            }
        }
        std::stable_sort(valid.begin(), valid.end(),
                         [](const llama_logit_bias & a, const llama_logit_bias & b) { return a.token < b.token; });
        std::vector<llama_logit_bias> merged;
        merged.reserve(valid.size());
        for (const llama_logit_bias & b : valid) {
            if (!merged.empty() && merged.back().token == b.token) {
                merged.back().bias += b.bias;
            } else {
                merged.push_back(b);
            }
        }
        merged.erase(std::remove_if(merged.begin(), merged.end(),
                                    [](const llama_logit_bias & b) { return !std::isfinite(b.bias) || b.bias == 0.0f; }),
                     merged.end());

        llama_sampler * chain = nullptr;
        if (p->temperature > 0.0f) {
            // llama-server's chain for Iris's requests (research §4): logit_bias (+ the vocab's
            // suppress tokens at -inf) -> top_k -> top_p -> min_p -> temperature -> dist(seed).
            std::vector<llama_logit_bias> all = merged;
            for (llama_token t : s->suppress) { all.push_back({t, -INFINITY}); }
            chain = llama_sampler_chain_init(llama_sampler_chain_default_params());
            if (!chain) { return nomem(fn); }
            auto add_sampler = [&](llama_sampler * sub) -> bool {
                if (!sub) {
                    llama_sampler_free(chain);
                    chain = nullptr;
                    return false;
                }
                llama_sampler_chain_add(chain, sub);
                return true;
            };
            if (!all.empty()) {
                if (!add_sampler(llama_sampler_init_logit_bias(s->n_vocab, (int32_t) all.size(), all.data()))) {
                    return nomem(fn);
                }
            }
            if (!add_sampler(llama_sampler_init_top_k(p->top_k)) ||
                !add_sampler(llama_sampler_init_top_p(p->top_p, 0)) ||
                !add_sampler(llama_sampler_init_min_p(p->min_p, 0)) ||
                !add_sampler(llama_sampler_init_temp_ext(p->temperature, 0.0f, 1.0f)) ||
                !add_sampler(llama_sampler_init_dist(p->seed))) {
                return nomem(fn);
            }
        }
        if (s->chain) { llama_sampler_free(s->chain); }
        bool any_pos = false;
        for (const llama_logit_bias & b : merged) {
            if (b.bias > 0.0f) { any_pos = true; break; }
        }
        s->chain             = chain;
        s->biases            = std::move(merged);
        s->has_positive_bias = any_pos;
        s->temperature       = p->temperature > 0.0f ? p->temperature : 0.0f;
        sync_backend_sampler(s);
        return IRIS_OK;
    } catch (const std::bad_alloc &) {
        return nomem(fn);
    } catch (...) {
        return internal(fn);
    }
}

int32_t iris_session_retired_pickers(const iris_session * s) {
    return s ? (int32_t) s->backend_retired.size() : 0;
}

size_t iris_session_snapshot_size(iris_session * s) {
    if (!s) { set_error("iris_session_snapshot_size: no session"); return 0; }
    try {
        return llama_state_seq_get_size(s->ctx, 0);
    } catch (...) {
        set_error("iris_session_snapshot_size: internal error (exception)");
        return 0;
    }
}

iris_status iris_session_snapshot(iris_session * s, uint8_t * dst, size_t cap, size_t * written) {
    static const char * fn = "iris_session_snapshot";
    if (written) { *written = 0; }
    if (!s || !dst || !written) { set_error("%s: invalid arguments", fn); return IRIS_E_INVALID; }
    if (s->dirty) { set_error("%s: the session is dirty", fn); return IRIS_E_INVALID; }
    // Reads state only: a failure leaves the session as it was.
    try {
        clear_error();
        const size_t need = llama_state_seq_get_size(s->ctx, 0);
        if (need == 0 || cap < need) {
            set_error("%s: the buffer holds %zu bytes, the state needs %zu", fn, cap, need);
            return IRIS_E_INVALID;
        }
        const size_t w = llama_state_seq_get_data(s->ctx, dst, cap, 0);
        if (w == 0) { set_error("%s: llama.cpp couldn't write the state", fn); return IRIS_E_STATE; }
        *written = w;
        return IRIS_OK;
    } catch (const std::bad_alloc &) {
        return nomem(fn);
    } catch (...) {
        return internal(fn);
    }
}

iris_status iris_session_restore(iris_session * s, const uint8_t * src, size_t n, int32_t n_past) {
    static const char * fn = "iris_session_restore";
    if (!s || !src || n == 0 || n_past < 0 || (uint32_t) n_past > s->n_ctx) {
        set_error("%s: invalid arguments", fn);
        return IRIS_E_INVALID;
    }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        s->kept_rows = 0;
        llama_memory_seq_rm(s->mem, 0, -1, -1);
        const size_t r = llama_state_seq_set_data(s->ctx, src, n, 0);
        if (r == 0) {
            s->dirty = true;
            set_error("%s: llama.cpp refused the snapshot (another model or session layout?)", fn);
            return IRIS_E_STATE;
        }
        if (llama_memory_seq_pos_max(s->mem, 0) != n_past - 1) {
            s->dirty = true;
            set_error("%s: the snapshot doesn't hold %d tokens", fn, n_past);
            return IRIS_E_STATE;
        }
        s->n_past = n_past;
        s->dirty = false;
        return IRIS_OK;
    });
}

iris_status iris_session_prefill(iris_session * s, const iris_token * toks, int32_t n, iris_cancel * cancel,
                                 iris_token * next) {
    static const char * fn = "iris_session_prefill";
    if (!s || n < 0 || (n > 0 && !toks) || (next && n == 0)) {
        set_error("%s: invalid arguments", fn);
        return IRIS_E_INVALID;
    }
    if (s->dirty) { set_error("%s: the session is dirty", fn); return IRIS_E_INVALID; }
    if ((int64_t) s->n_past + n > (int64_t) s->n_ctx) {
        set_error("%s: %d more tokens don't fit (n_past %d, n_ctx %u)", fn, n, s->n_past, s->n_ctx);
        return IRIS_E_CONTEXT_FULL;
    }
    for (int32_t i = 0; i < n; i++) {
        if (!valid_token(s, toks[i])) { set_error("%s: token %d is out of range", fn, i); return IRIS_E_INVALID; }
    }
    if (n == 0) { return IRIS_OK; }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        ActiveCancel active(s, cancel);
        s->kept_rows = 0;
        iris_status st = prefill_chunks(s, toks, n, cancel, next != nullptr, fn);
        if (st != IRIS_OK) { return st; }
        if (next) {
            llama_token t = 0;
            const int32_t last_idx = s->batch.n_tokens > 0 ? s->batch.n_tokens - 1 : -1;
            st = sample_next(s, last_idx, &t, fn);
            if (st != IRIS_OK) { return st; }
            *next = t;
        }
        return IRIS_OK;
    });
}

iris_status iris_session_step(iris_session * s, iris_token y, iris_cancel * cancel, iris_token * next) {
    static const char * fn = "iris_session_step";
    if (!s || !next || !valid_token(s, y)) {
        set_error("%s: invalid arguments", fn);
        return IRIS_E_INVALID;
    }
    if (s->dirty) { set_error("%s: the session is dirty", fn); return IRIS_E_INVALID; }
    if ((uint32_t) s->n_past + 1 > s->n_ctx) {
        set_error("%s: the context is full (n_ctx %u)", fn, s->n_ctx);
        return IRIS_E_CONTEXT_FULL;
    }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        ActiveCancel active(s, cancel);
        s->kept_rows = 0;
        if (stop_requested(s, cancel)) { return cancelled_before(s, fn); }
        const llama_token tok = y;
        fill_batch(s, 1, s->n_past, &tok, 1, nullptr, true, true);
        iris_status st = decode(s, fn);
        if (st != IRIS_OK) { return st; }
        s->n_past += 1;
        llama_token t = 0;
        st = sample_next(s, 0, &t, fn);
        if (st != IRIS_OK) { return st; }
        *next = t;
        return IRIS_OK;
    });
}

iris_status iris_session_verify(iris_session * s, iris_token y, const iris_token * d, int32_t n, iris_cancel * cancel,
                                iris_token * targets, int32_t * accepted) {
    static const char * fn = "iris_session_verify";
    if (accepted) { *accepted = 0; }
    if (!s || !d || !targets || !accepted || n < 1 || (int64_t) n + 1 > (int64_t) s->n_outputs_max ||
        !valid_token(s, y)) {
        set_error("%s: invalid arguments (need 1 <= n and 1 + n <= n_outputs_max)", fn);
        return IRIS_E_INVALID;
    }
    if (s->temperature > 0.0f) { set_error("%s: verify is greedy only (temperature > 0)", fn); return IRIS_E_INVALID; }
    if (s->rollback == IRIS_ROLLBACK_UNSUPPORTED) {
        set_error("%s: this model's memory can't take back draft tokens", fn);
        return IRIS_E_INVALID;
    }
    if (s->dirty) { set_error("%s: the session is dirty", fn); return IRIS_E_INVALID; }
    if ((int64_t) s->n_past + 1 + n > (int64_t) s->n_ctx) {
        set_error("%s: the draft doesn't fit (n_past %d, n %d, n_ctx %u)", fn, s->n_past, n, s->n_ctx);
        return IRIS_E_CONTEXT_FULL;
    }
    for (int32_t i = 0; i < n; i++) {
        if (!valid_token(s, d[i])) { set_error("%s: draft token %d is out of range", fn, i); return IRIS_E_INVALID; }
    }
    return session_guard(s, fn, [&]() -> iris_status {
        clear_error();
        ActiveCancel active(s, cancel);
        s->kept_rows = 0;
        if (stop_requested(s, cancel)) { return cancelled_before(s, fn); }

        const int32_t p_before = s->n_past;
        const bool use_ckpt = s->rollback == IRIS_ROLLBACK_CHECKPOINT ||
                              (s->rollback == IRIS_ROLLBACK_RS && (uint32_t) n > s->n_rs_seq);
        size_t ckpt_bytes = 0;
        llama_state_seq_flags ckpt_flags = LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY;
        if (use_ckpt) {
            // Only the partial state (recurrent / SWA): the attention tail is trimmed by seq_rm.
            // On GPU, try ON_DEVICE first to keep recurrent state copies in VRAM (zero PCIe).
            if (s->on_device_ckpt) {
                const llama_state_seq_flags dev_flags =
                    LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY | LLAMA_STATE_SEQ_FLAGS_ON_DEVICE;
                const size_t need = llama_state_seq_get_size_ext(s->ctx, 0, dev_flags);
                if (need > 0) {
                    if (s->ckpt.size() < need) { s->ckpt.resize(need); }
                    ckpt_bytes = llama_state_seq_get_data_ext(s->ctx, s->ckpt.data(), s->ckpt.size(), 0, dev_flags);
                    if (ckpt_bytes > 0) { ckpt_flags = dev_flags; }
                }
                if (ckpt_bytes == 0) { s->on_device_ckpt = false; }
            }
            if (ckpt_bytes == 0) {
                const size_t need = llama_state_seq_get_size_ext(s->ctx, 0, LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY);
                if (need == 0) { return broken(s, fn, "no partial state to checkpoint"); }
                if (s->ckpt.size() < need) { s->ckpt.resize(need); }
                ckpt_bytes = llama_state_seq_get_data_ext(s->ctx, s->ckpt.data(), s->ckpt.size(), 0,
                                                          LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY);
                if (ckpt_bytes == 0) {
                    s->dirty = true;
                    set_error("%s: couldn't checkpoint the partial state", fn);
                    return IRIS_E_STATE;
                }
            }
        }

        // On hybrid CPUs (<= 16 tokens) and 3-4 core CPUs (<= 8 tokens) with separate decode/batch
        // pools, route small PLD verify batches through the decode pool (`s->tp`) via O(1) pointer
        // swap: avoids LP-E stragglers on hybrid CPUs and cross-pool wake thrash / UI core starvation
        // on low-core PCs (`poll = 0`).
        struct SmallVerifyPoolGuard {
            iris_session * s;
            bool           swapped;
            SmallVerifyPoolGuard(iris_session * s_, int32_t batch_tokens)
                : s(s_), swapped(s_->small_verify_tp_max > 0 && batch_tokens <= s_->small_verify_tp_max) {
                if (swapped) {
                    // Match `cparams.n_threads_batch` to `s->tp`'s capacity (`s->n_threads`) before
                    // routing a multi-token verify batch through `s->tp`, or ggml reads past `tp`'s
                    // allocated worker array (`n_threads < n_threads_batch` -> 0xC0000005).
                    llama_set_n_threads(s->ctx, s->n_threads, s->n_threads);
                    llama_attach_threadpool(s->ctx, s->tp, s->tp);
                }
            }
            ~SmallVerifyPoolGuard() {
                if (swapped) {
                    llama_set_n_threads(s->ctx, s->n_threads, s->n_threads_batch);
                    llama_attach_threadpool(s->ctx, s->tp, s->tp_batch);
                }
            }
        };
        SmallVerifyPoolGuard tp_guard(s, n + 1);

        // [y, d0 .. dn-1] at p_before .. p_before + n, a logits row for every token.
        const llama_token head = y;
        fill_batch(s, n + 1, p_before, &head, 1, d, true, true);
        iris_status st = decode(s, fn);
        if (st != IRIS_OK) { return st; }

        int32_t a = 0;
        if (s->keep_logits) {
            s->kept.resize((size_t) (n + 1) * (size_t) s->n_vocab);
            for (int32_t i = 0; i <= n; i++) {
                llama_token t = 0;
                st = pick_greedy(s, i, i, &t, fn);
                if (st != IRIS_OK) { return st; }
                targets[i] = t;
            }
            s->kept_rows = n + 1;
            while (a < n && targets[a] == d[a]) { a++; }
        } else {
            // Early-exit argmax: stop scanning remaining draft rows on the first mismatch.
            a = n;
            for (int32_t i = 0; i <= n; i++) {
                llama_token t = 0;
                st = pick_greedy(s, i, -1, &t, fn);
                if (st != IRIS_OK) { return st; }
                targets[i] = t;
                if (i < n && t != d[i]) {
                    a = i;
                    break;
                }
            }
        }
        const int32_t keep = p_before + a + 1;   // y and the accepted drafts stay

        if (a < n) {
            // Check cancel before expensive recurrent checkpoint restore + replay decode.
            if (stop_requested(s, cancel)) { return cancelled_before(s, fn); }
            if (use_ckpt) {
                // Restore the partial state from before the batch, drop everything the batch wrote,
                // and replay [y, d0 .. d(a-1)] without logits (llama-server's own path).
                if (llama_state_seq_set_data_ext(s->ctx, s->ckpt.data(), ckpt_bytes, 0, ckpt_flags) == 0) {
                    s->dirty = true;
                    set_error("%s: couldn't restore the checkpoint", fn);
                    return IRIS_E_STATE;
                }
                if (!llama_memory_seq_rm(s->mem, 0, p_before, -1)) {
                    s->dirty = true;
                    set_error("%s: llama.cpp refused to drop the verify batch", fn);
                    return IRIS_E_STATE;
                }
                fill_batch(s, a + 1, p_before, &head, 1, d, false, false);
                st = decode(s, fn);
                if (st != IRIS_OK) { return st; }
            } else if (!llama_memory_seq_rm(s->mem, 0, keep, -1)) {
                s->dirty = true;
                set_error("%s: llama.cpp refused to drop the rejected draft tokens", fn);
                return IRIS_E_STATE;
            }
        }
        if (llama_memory_seq_pos_max(s->mem, 0) != keep - 1) {
            s->dirty = true;
            set_error("%s: the sequence doesn't end where it should after rollback", fn);
            return IRIS_E_STATE;
        }
        s->n_past = keep;
        *accepted = a;
        return IRIS_OK;
    });
}

iris_status iris_session_last_logits(iris_session * s, int32_t row, float * dst, int32_t cap) {
    static const char * fn = "iris_session_last_logits";
    if (!s || !dst || cap < s->n_vocab) { set_error("%s: invalid arguments", fn); return IRIS_E_INVALID; }
    if (!s->keep_logits) { set_error("%s: the session wasn't created with keep_logits", fn); return IRIS_E_INVALID; }
    if (row < 0 || row >= s->kept_rows) { set_error("%s: no such row in the last decode", fn); return IRIS_E_INVALID; }
    std::memcpy(dst, s->kept.data() + (size_t) row * (size_t) s->n_vocab, sizeof(float) * (size_t) s->n_vocab);
    return IRIS_OK;
}

} // extern "C"

#else  // !IRIS_HAVE_LLAMA
// ---------------------------------------------------------------------------------------------
// Stub: built without llama.cpp. Nothing is loaded; every engine call says so.
// ---------------------------------------------------------------------------------------------

#if defined(__APPLE__)
#  include <sys/sysctl.h>
#endif

struct iris_model {};
struct iris_session {};

namespace {
iris_status unavailable(const char * fn) {
    set_error("%s: this build has no llama.cpp", fn);
    return IRIS_E_UNAVAILABLE;
}
} // namespace

extern "C" {

int32_t iris_cpu_physical_cores(void) {
#if defined(__APPLE__)
    int total = 0;
    size_t len = sizeof(total);
    if (sysctlbyname("hw.physicalcpu", &total, &len, nullptr, 0) == 0 && total > 0) {
        return (int32_t) total;
    }
#endif
    const unsigned hc = std::thread::hardware_concurrency();
    const int n = hc == 0 ? 4 : (hc <= 4 ? (int) hc : (int) hc / 2);
    return (int32_t) std::max(1, n);
}

iris_status iris_backend_init(const char *, const char *, char * desc, size_t cap) {
    if (desc && cap > 0) { desc[0] = '\0'; }
    return unavailable("iris_backend_init");
}

void iris_backend_gpu_info(iris_gpu_info * out) {
    if (out) { std::memset(out, 0, sizeof(*out)); }
}

void iris_backend_gpu_driver(char * out, size_t cap) {
    if (out && cap > 0) { out[0] = 0; }
}

iris_status iris_model_load(const iris_model_params *, iris_model ** out) {
    if (out) { *out = nullptr; }
    return unavailable("iris_model_load");
}

void iris_model_get_info(const iris_model *, iris_model_info * out) {
    if (out) { std::memset(out, 0, sizeof(*out)); }
}

void iris_model_free(iris_model *) {}

iris_status iris_model_load_addon(iris_model *, const char *) { return unavailable("iris_model_load_addon"); }
bool        iris_model_has_addon(const iris_model *) { return false; }

int32_t iris_tokenize(const iris_model *, const char *, int32_t, bool, bool, iris_token *, int32_t) {
    unavailable("iris_tokenize");
    return INT32_MIN;
}

int32_t iris_token_bytes(const iris_model *, iris_token, char *, int32_t) {
    unavailable("iris_token_bytes");
    return INT32_MIN;
}

bool iris_token_is_eog(const iris_model *, iris_token) { return false; }
bool iris_token_is_control(const iris_model *, iris_token) { return false; }

iris_status iris_session_new(iris_model *, const iris_session_params *, iris_session ** out) {
    if (out) { *out = nullptr; }
    return unavailable("iris_session_new");
}

void        iris_session_free(iris_session *) {}
int32_t     iris_session_n_past(const iris_session *) { return -1; }
bool        iris_session_is_dirty(const iris_session *) { return true; }
iris_status iris_session_clear(iris_session *) { return unavailable("iris_session_clear"); }
iris_status iris_session_use_addon(iris_session *, bool) { return unavailable("iris_session_use_addon"); }
bool        iris_session_uses_addon(const iris_session *) { return false; }
iris_status iris_session_trim(iris_session *, int32_t) { return unavailable("iris_session_trim"); }
int32_t     iris_session_prefix_slots(const iris_session *) { return 0; }
iris_status iris_session_slot_save(iris_session *, int32_t) { return unavailable("iris_session_slot_save"); }
iris_status iris_session_slot_load(iris_session *, int32_t, int32_t) { return unavailable("iris_session_slot_load"); }
iris_status iris_session_slot_clear(iris_session *, int32_t) { return unavailable("iris_session_slot_clear"); }
size_t      iris_session_slot_snapshot_size(iris_session *, int32_t) {
    unavailable("iris_session_slot_snapshot_size");
    return 0;
}
iris_status iris_session_slot_snapshot(iris_session *, int32_t, uint8_t *, size_t, size_t * written) {
    if (written) { *written = 0; }
    return unavailable("iris_session_slot_snapshot");
}
void        iris_session_request_shutdown(iris_session *) {}
int32_t     iris_session_rollback_kind(const iris_session *) { return IRIS_ROLLBACK_UNSUPPORTED; }

iris_status iris_session_warmup(iris_session *, iris_cancel *, iris_rates *) {
    return unavailable("iris_session_warmup");
}

iris_status iris_session_prepare(iris_session *, const iris_session_params *, const iris_shape *, int32_t n,
                                 int32_t, iris_cancel *, int32_t * left) {
    if (left) { *left = std::max(0, n); }
    return unavailable("iris_session_prepare");
}

iris_status iris_session_set_sampling(iris_session *, const iris_sampling *) {
    return unavailable("iris_session_set_sampling");
}

int32_t iris_session_retired_pickers(const iris_session *) { return 0; }

size_t iris_session_snapshot_size(iris_session *) {
    unavailable("iris_session_snapshot_size");
    return 0;
}

iris_status iris_session_snapshot(iris_session *, uint8_t *, size_t, size_t * written) {
    if (written) { *written = 0; }
    return unavailable("iris_session_snapshot");
}

iris_status iris_session_restore(iris_session *, const uint8_t *, size_t, int32_t) {
    return unavailable("iris_session_restore");
}

iris_status iris_session_prefill(iris_session *, const iris_token *, int32_t, iris_cancel *, iris_token *) {
    return unavailable("iris_session_prefill");
}

iris_status iris_session_step(iris_session *, iris_token, iris_cancel *, iris_token *) {
    return unavailable("iris_session_step");
}

iris_status iris_session_verify(iris_session *, iris_token, const iris_token *, int32_t, iris_cancel *, iris_token *,
                                int32_t * accepted) {
    if (accepted) { *accepted = 0; }
    return unavailable("iris_session_verify");
}

iris_status iris_session_last_logits(iris_session *, int32_t, float *, int32_t) {
    return unavailable("iris_session_last_logits");
}

} // extern "C"

#endif  // IRIS_HAVE_LLAMA
