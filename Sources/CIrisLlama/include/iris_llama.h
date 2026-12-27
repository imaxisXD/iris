/* iris_llama.h: Iris's C ABI over llama.cpp (pinned b12110 = cd959bae99ff, scripts/llama/PIN).
 * Pure C99. No llama.cpp or ggml type appears here: every handle is opaque, and Swift imports
 * only this header (module CIrisLlama). Upstream API churn is absorbed in iris_llama.cpp.
 *
 * BUILD MODES
 *   IRIS_HAVE_LLAMA undefined (stub): iris_abi_version, iris_last_error, iris_set_log,
 *     iris_sha256 and the iris_cancel_* tokens work; every backend, model and session function
 *     returns IRIS_E_UNAVAILABLE (or the documented empty value) and touches nothing.
 *   IRIS_HAVE_LLAMA: the real engine.
 *     + IRIS_GGML_DL: ggml was built with GGML_BACKEND_DL (Windows: upstream's DLLs); the CPU
 *       backend is one of the ggml-cpu-<variant> libraries in `dir`, chosen by iris_backend_init.
 *     + IRIS_GGML_DELAYLOAD (Windows only): the exe links llama.dll, ggml.dll and ggml-base.dll
 *       with /DELAYLOAD and delayimp.lib; iris_backend_init preflights the imports.
 *
 * THREADING
 *   ANY THREAD, ANY TIME: iris_abi_version, iris_last_error (per-thread), iris_set_log,
 *     iris_sha256, iris_cancel_new/fire/fired, and iris_session_request_shutdown (while the
 *     session is alive). iris_cancel_free only once no call can still read the token.
 *   ONE THREAD AT A TIME: iris_backend_init (internally serialised).
 *   WORKER-CONFINED: every iris_model_* / iris_token* / iris_session_* function except
 *     iris_session_request_shutdown. Call them from the one thread that created the model and its
 *     sessions; nothing here is safe to call concurrently on the same handle.
 *   No function throws, longjmps or calls back into the caller except the log hook. llama.cpp's
 *   own GGML_ASSERT/GGML_ABORT still abort the process: the shim validates arguments first so
 *   that misuse returns IRIS_E_INVALID instead.
 *
 * OWNERSHIP
 *   Every object the shim allocates is freed only by the shim (iris_*_free). Every buffer
 *   crossing the boundary is caller-owned with an explicit capacity; nothing here retains a
 *   caller pointer past the call, except the cancel token an in-flight call is polling and the
 *   log hook's `user`. Order of teardown: sessions, then their model.
 *
 * PRIVACY
 *   iris_last_error and the log hook never carry prompt, draft or answer text, or file paths.
 *   llama.cpp's own messages at IRIS_LOG_WARN and above don't either; keep min_level >= WARN in
 *   release builds.
 */
#ifndef IRIS_LLAMA_H
#define IRIS_LLAMA_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define IRIS_LLAMA_ABI 5u

typedef int32_t iris_status;
#define IRIS_OK              0
#define IRIS_CANCELLED       1  /* the token fired or the session is shutting down; session DIRTY */
#define IRIS_E_INVALID      -1  /* misuse: bad arguments, dirty session, verify with temperature > 0 */
#define IRIS_E_UNAVAILABLE  -2  /* built without llama.cpp, backend not initialised, a library or
                                   CPU variant missing or unloadable */
#define IRIS_E_LOAD         -3  /* model file unreadable or unsupported */
#define IRIS_E_NOMEM        -4  /* context / KV / compute allocation failed */
#define IRIS_E_CONTEXT_FULL -5  /* n_past + n > n_ctx (checked first: nothing touched, still clean),
                                   or llama found no KV slot (decode == 1: session DIRTY) */
#define IRIS_E_DECODE       -6  /* llama_decode failed; session DIRTY */
#define IRIS_E_STATE        -7  /* snapshot refused or rollback refused; session DIRTY (except from
                                   iris_session_snapshot, which never changes the session) */
#define IRIS_E_INTERNAL     -8  /* caught exception or broken invariant; session DIRTY */

typedef int32_t iris_token;
typedef struct iris_cancel  iris_cancel;
typedef struct iris_model   iris_model;
typedef struct iris_session iris_session;

/* ---- library ------------------------------------------------------------------------------ */

/* IRIS_LLAMA_ABI of the compiled shim; compare before anything else. */
uint32_t     iris_abi_version(void);
/* Bounded, sanitised English sentence for the last error on THIS thread ("" if none). The pointer
 * stays valid until the next iris_* call on this thread. Never user text. */
const char * iris_last_error(void);
/* 1 if this shim was compiled with llama.cpp (IRIS_HAVE_LLAMA), else 0. */
int32_t      iris_has_llama(void);
/* Physical CPU core count (>= 1), using GetLogicalProcessorInformationEx on Windows and
 * sysctl hw.physicalcpu on macOS. Works in both build modes before iris_backend_init. */
int32_t      iris_cpu_physical_cores(void);

/* SHA-256 (FIPS 180-4) of `n` bytes, self-contained (no OpenSSL / CommonCrypto / BCrypt).
 * Works in both build modes; `data` may be NULL when n == 0. */
void         iris_sha256(const void * data, size_t n, uint8_t out[32]);

/* ---- logging ------------------------------------------------------------------------------ */

#define IRIS_LOG_DEBUG 0
#define IRIS_LOG_INFO  1
#define IRIS_LOG_WARN  2
#define IRIS_LOG_ERROR 3
/* `msg` is one fragment of llama.cpp's output (it may lack or end in '\n'), valid only during the
 * call. Called from any thread, including ggml's compute threads: never block, never call back
 * into the shim. A message from ggml just before it aborts the process arrives at
 * IRIS_LOG_ERROR prefixed "ggml abort: ". */
typedef void (*iris_log_fn)(int32_t level, const char * msg, void * user);
/* Routes llama.cpp and ggml's logging, and ggml's abort message, to `fn` for messages at
 * `min_level` and above. NULL `fn` silences everything (the default). Never writes to stdout.
 * Any thread, any time; the hook is attached to llama.cpp inside iris_backend_init, so calling
 * this first loads nothing. */
void         iris_set_log(iris_log_fn fn, void * user, int32_t min_level);

/* ---- backend ------------------------------------------------------------------------------ */

/* Initialises llama.cpp with one CPU backend and, when present and usable on Windows, the
 * Vulkan GPU backend (`ggml-vulkan.dll`). Must succeed before any model call.
 *
 * IRIS_GGML_DL builds: `dir` is the absolute UTF-8 directory holding the libraries (Windows:
 *   llama.dll, ggml.dll, ggml-base.dll, libomp.dll, ggml-cpu-<variant>.dll and optional
 *   ggml-vulkan.dll; elsewhere libggml-cpu-<variant>.so). Only files in `dir` are loaded, by
 *   absolute path: never the current directory, PATH, GGML_BACKEND_DIR or GGML_BACKEND_PATH.
 *   Windows preloads libomp, ggml-base, ggml and llama in dependency order first. Every
 *   ggml-cpu-<variant> is scored on this CPU; the best (or `force_variant`, e.g. "haswell",
 *   which must exist and run here) is registered, the others unloaded. Then, unless
 *   IRIS_LLAMA_GPU disables it, ggml-vulkan.dll is probed; a missing driver, broken ICD or
 *   software-only adapter is ignored so CPU inference always succeeds.
 * Static builds (the Mac): `dir` is ignored; `force_variant` must be NULL or "".
 *
 * First success wins: later calls return IRIS_OK and the same `desc` without reloading (their
 * arguments are ignored). A failed call loads nothing and may be retried.
 * `desc` (may be NULL) receives "<variant>: <features>" (with " | <gpu>" appended when a
 * hardware Vulkan GPU is registered), e.g. "haswell: SSE3 SSSE3 AVX AVX2 ..."; truncated to cap-1. */
iris_status iris_backend_init(const char * dir, const char * force_variant, char * desc, size_t cap);

#define IRIS_GPU_NONE       0
#define IRIS_GPU_DISCRETE   1
#define IRIS_GPU_INTEGRATED 2

typedef struct {
    bool     available;    /* true when a usable hardware GPU was registered */
    int32_t  kind;         /* IRIS_GPU_NONE, IRIS_GPU_DISCRETE or IRIS_GPU_INTEGRATED */
    uint64_t vram_free;    /* live free device memory in bytes (0 if unknown) */
    uint64_t vram_total;   /* total device memory in bytes (0 if unknown) */
    char     name[64];     /* ggml device name, e.g. "Vulkan0"; NUL-terminated */
    char     desc[128];    /* hardware description, e.g. "NVIDIA GeForce RTX 4060"; NUL-terminated */
} iris_gpu_info;

/* Describes the hardware GPU registered by iris_backend_init (with fresh free-VRAM query when
 * available), or zeroed with available=false when CPU-only or before iris_backend_init. */
void iris_backend_gpu_info(iris_gpu_info * out);
/* Changes whenever that GPU's driver would have to build its programs again (another version of it,
 * another card): 16 hex digits, or "" when CPU-only or the driver can't be asked. Asks afresh, which
 * takes a real driver about a quarter of a second. */
void iris_backend_gpu_driver(char * out, size_t cap);

/* ---- cancel tokens: ANY THREAD ------------------------------------------------------------- */

/* NULL only when out of memory. */
iris_cancel * iris_cancel_new(void);
/* Idempotent, lock-free, never blocks. A call polling this token returns IRIS_CANCELLED within
 * one graph node of compute. */
void          iris_cancel_fire(iris_cancel * c);
bool          iris_cancel_fired(const iris_cancel * c);   /* false for NULL */
/* Only once no in-flight call can still read it. NULL is a no-op. */
void          iris_cancel_free(iris_cancel * c);

/* ---- model --------------------------------------------------------------------------------- */

typedef struct {
    const char *  path;                /* UTF-8, absolute */
    bool          repack;              /* weight repacking (llama's use_extra_bufts) = !LlamaBudget.noRepack */
    bool          vocab_only;          /* tokenizer, metadata and template only: no weights, no sessions */
    int32_t       n_gpu_layers;        /* 0 = CPU only; < 0 = all layers on GPU; > 0 = N layers on GPU */
    bool          host_per_layer_embd; /* keep Gemma 4 per_layer_token_embd in host RAM to fit all
                                          transformer layers into 4-6 GB GPUs */
    iris_cancel * cancel;              /* polled by the load progress callback; may be NULL */
} iris_model_params;

typedef struct {
    int32_t n_vocab;             /* tokens in the vocabulary */
    int32_t n_ctx_train;
    int32_t n_layer;
    int32_t n_swa;               /* sliding-window size; 0 if none */
    int32_t default_top_k;       /* GGUF general.sampling.top_k, or 40 when absent (Gemma 4: 64) */
    bool    recurrent;           /* llama_model_is_recurrent */
    bool    hybrid;              /* llama_model_is_hybrid (Qwen 3.5: attention + gated delta net) */
    bool    add_bos;             /* the tokenizer adds BOS when add_special is true */
    bool    using_gpu;           /* true when at least one layer was offloaded to the GPU device */
    int32_t n_gpu_layers;        /* actual layers offloaded (0 on CPU; n_layer+1 for full offload) */
    char    arch[32];            /* general.architecture, e.g. "qwen35", "gemma4"; NUL-terminated */
    uint8_t template_sha256[32]; /* SHA-256 of tokenizer.chat_template's bytes; zeros if none */
} iris_model_info;

/* Loads the model (mmap). Uses the registered hardware GPU when `n_gpu_layers != 0` and a GPU is
 * available, else CPU only. IRIS_CANCELLED if `cancel` fired during the load (nothing is left
 * allocated). On success *out is a new model. */
iris_status iris_model_load(const iris_model_params * params, iris_model ** out);
void        iris_model_get_info(const iris_model * m, iris_model_info * out);
/* After every session on it is freed. NULL is a no-op. */
void        iris_model_free(iris_model * m);

/* The model's add-on: a small file trained to go with this very model (llama.cpp's LoRA GGUF). Its
 * matrices are added while a session has it on (iris_session_use_addon); the model's own weights
 * never change. One per model, before the first session on it (a session's working memory is sized
 * with it), freed with the model. IRIS_E_LOAD for a file that is damaged or made for another shape
 * of model: `m` is then as it was. That it was made for this very model is the caller's to know: two
 * trainings of one model have the same shape. */
iris_status iris_model_load_addon(iris_model * m, const char * path);
bool        iris_model_has_addon(const iris_model * m);   /* false for NULL */

/* Tokenizes `n_bytes` of UTF-8 (no NUL needed). Returns the token count (<= cap), or -(needed)
 * when cap is too small (`out` may be NULL with cap 0 to ask), or INT32_MIN on invalid
 * arguments or overflow (see iris_last_error). add_special: BOS/EOS as the model wants;
 * parse_special: control-token text becomes control tokens (what llama-server does). */
int32_t iris_tokenize(const iris_model * m, const char * utf8, int32_t n_bytes, bool add_special,
                      bool parse_special, iris_token * out, int32_t cap);
/* The token's raw bytes (special=false: control tokens render as nothing), possibly a partial
 * UTF-8 sequence. Returns the byte count (<= cap), -(needed) when cap is too small, or
 * INT32_MIN for an invalid model or token. Not NUL-terminated. */
int32_t iris_token_bytes(const iris_model * m, iris_token t, char * buf, int32_t cap);
bool    iris_token_is_eog(const iris_model * m, iris_token t);      /* false when out of range */
bool    iris_token_is_control(const iris_model * m, iris_token t);  /* false when out of range */

/* ---- session: one llama_context, one sequence ---------------------------------------------- */

#define IRIS_KV_F16  0
#define IRIS_KV_Q8_0 1   /* quantised V needs flash attention, which AUTO turns on */

typedef struct {
    uint32_t n_ctx;            /* tokens of context, e.g. 6144 */
    uint32_t n_ubatch;         /* tokens per decode step (n_batch = n_ubatch), e.g. 256 */
    uint32_t n_outputs_max;    /* rows with logits per decode: 1 + the largest PLD draft (32);
                                  1 <= n_outputs_max <= n_ubatch */
    int32_t  n_threads;        /* generation threads; <= 0: physical cores */
    int32_t  n_threads_batch;  /* prefill threads; <= 0: same as n_threads */
    int32_t  kv_type;          /* IRIS_KV_F16 or IRIS_KV_Q8_0 */
    uint32_t n_rs_seq;         /* recurrent-state rollback snapshots (hybrid models only; others
                                  clamp to 0). 0 = checkpoint + replay rollback. Needs
                                  n_ubatch >= n_rs_seq + 2. */
    uint32_t n_prefix_slots;   /* persistent prefix slots (1..n_prefix_slots) kept resident in KV
                                  / recurrent memory alongside active sequence 0. 0 = single-seq
                                  mode (no extra memory). Max 16. */
    bool     offload_kqv;      /* offload KQV ops and KV cache to GPU when the model uses GPU */
    bool     swa_full;         /* allocate full-size SWA cache (true enables zero-copy multi-slot
                                  prefix sharing on SWA models like Gemma 4) */
    bool     keep_logits;      /* test hook: keep every biased logits row of the last
                                  prefill/step/verify for iris_session_last_logits (costs
                                  rows x n_vocab floats per decode); false in production */
} iris_session_params;

/* Threads: IRIS_LLAMA_THREADS in the environment (a positive integer) overrides n_threads and
 * n_threads_batch, for benchmarks. The session owns a persistent thread pool, freed with it. */
iris_status iris_session_new(iris_model * m, const iris_session_params * params, iris_session ** out);
/* NULL is a no-op. Never concurrently with a call on the session. */
void        iris_session_free(iris_session * s);
/* Tokens in the sequence (the next decoded token lands at this position); -1 for NULL. */
int32_t     iris_session_n_past(const iris_session * s);
/* A dirty session refuses prefill/step/verify/snapshot until iris_session_clear or a successful
 * iris_session_restore. True for NULL. */
bool        iris_session_is_dirty(const iris_session * s);
/* Empties the sequence: n_past 0, clean. Keeps sampling settings. */
iris_status iris_session_clear(iris_session * s);
/* Whether `s` reads and writes with its model's add-on from now on. Off in a new session. A change
 * empties the sequence, because what the other weights read is no start for these: nothing would
 * fail, the answer would just be another. Resident slots stay: each knows which weights read it, and
 * iris_session_slot_load refuses one of the other's. The caller keeps its snapshots apart the same
 * way. llama.cpp plans its work anew at the next decode after a change, which takes a few
 * milliseconds, so don't change it back and forth for nothing. IRIS_E_STATE when the model has none. */
iris_status iris_session_use_addon(iris_session * s, bool on);
bool        iris_session_uses_addon(const iris_session * s);   /* false for NULL */
/* In-place KV trim to `n_keep` tokens (0 <= n_keep <= n_past) on a clean attention-only session
 * (IRIS_ROLLBACK_ATTN). Avoids re-uploading a saved prefix snapshot over PCIe/RAM on consecutive
 * requests sharing the same prefix. Returns IRIS_E_STATE when the session isn't trimmable. */
iris_status iris_session_trim(iris_session * s, int32_t n_keep);
/* Number of persistent prefix slots configured on `s` (0 for NULL or single-sequence sessions). */
int32_t     iris_session_prefix_slots(const iris_session * s);
/* Pins clean active sequence 0 (`n_past > 0`) into resident slot `slot` (1 .. n_prefix_slots),
 * replacing any prior occupant of `slot`. Leaves sequence 0 unchanged. Returns IRIS_E_STATE if
 * the session is dirty, empty, or the prefix cannot be pinned cleanly. */
iris_status iris_session_slot_save(iris_session * s, int32_t slot);
/* Clears active sequence 0 and copies resident slot `slot` into sequence 0 via zero-copy KV cell
 * sharing / GPU-to-GPU recurrent COW, verifying it holds `n_past` tokens. Leaves slots untouched.
 * IRIS_E_STATE for a slot saved with the add-on the other way (iris_session_use_addon). */
iris_status iris_session_slot_load(iris_session * s, int32_t slot, int32_t n_past);
/* Evicts resident slot `slot` (1 .. n_prefix_slots), freeing its cells without touching seq 0. */
iris_status iris_session_slot_clear(iris_session * s, int32_t slot);
/* Serializes resident slot `slot` (1 .. n_prefix_slots) directly to caller-owned bytes without
 * touching active sequence 0, allowing disk persistence to be deferred until after generation. */
size_t      iris_session_slot_snapshot_size(iris_session * s, int32_t slot);   /* 0 on error */
iris_status iris_session_slot_snapshot(iris_session * s, int32_t slot, uint8_t * dst, size_t cap,
                                       size_t * written);

/* ANY THREAD while `s` is alive (lock-free, one atomic store): every decode on `s`, in flight or
 * later, aborts within one graph node and returns IRIS_CANCELLED. Permanent; for unload. */
void        iris_session_request_shutdown(iris_session * s);

/* How iris_session_verify takes back rejected draft tokens in this session. */
#define IRIS_ROLLBACK_ATTN        0  /* attention-only memory (Gemma 4, incl. SWA): trim the tail */
#define IRIS_ROLLBACK_CHECKPOINT  1  /* recurrent/hybrid with n_rs_seq 0 (Qwen 3.5 default):
                                        partial checkpoint before verify, restore + replay after */
#define IRIS_ROLLBACK_RS          2  /* recurrent/hybrid with n_rs_seq > 0: llama's per-token
                                        snapshots; drafts longer than n_rs_seq use the checkpoint */
#define IRIS_ROLLBACK_UNSUPPORTED 3  /* verify refuses (IRIS_E_INVALID): use step */
int32_t     iris_session_rollback_kind(const iris_session * s);   /* UNSUPPORTED for NULL */

/* Pages in the weights and measures speed with this session's threads and KV type: clears,
 * decodes a 64-token synthetic batch (fewer if n_ctx is small), then 4 single steps, then clears.
 * OK: clean, n_past 0, `out` filled (may be NULL). CANCELLED: dirty, `out` untouched. */
typedef struct { double prefill_tok_s, decode_tok_s; } iris_rates;
iris_status iris_session_warmup(iris_session * s, iris_cancel * cancel, iris_rates * out);

/* One size of work a check asks for: `read` tokens read and the next one picked, then, if `guess`
 * > 0, that many guessed tokens verified. held_back: picked as with negative biases (a Fix).
 * goes_on: on top of what the shape before it read, and not from nothing. */
typedef struct { int32_t read, guess; bool held_back, goes_on; } iris_shape;

/* Runs each shape once, with the add-on as `s` has it now, so that a graphics card's driver builds the
 * programs a check needs now and not in the middle of one. Up to `at_once` side by side: `s` takes them in order, sessions made
 * from `helper` (small, freed before this returns) take the ones they have room for, last ones
 * first, on threads of their own that end here too. held_back only ever runs on a helper, so what `s` picks with stays as
 * it was; it is left out when there is none. A helper that can't be made is done without.
 * `left` (never NULL): shapes not run. OK: `s` is clean, n_past 0, prefix slots untouched, left 0.
 * Anything else: `s` may be dirty (iris_session_clear). A program being built is always finished
 * first, so CANCELLED can take a few seconds on a card that is slow at it. */
iris_status iris_session_prepare(iris_session * s, const iris_session_params * helper,
                                 const iris_shape * shapes, int32_t n, int32_t at_once,
                                 iris_cancel * cancel, int32_t * left);

/* Sampling for prefill(next) / step from now on. `biases` is copied: entries with a token
 * outside [0, n_vocab), a non-finite or zero bias are dropped; duplicates are summed (as MLX's
 * TokenLogitBias). temperature <= 0: greedy, argmax(logits + bias), first maximum on ties.
 * temperature > 0: llama-server's chain logit_bias -> top_k -> top_p -> min_p -> temp -> dist(seed);
 * top_k <= 0 disables top_k, top_p >= 1 and min_p <= 0 are no-ops. The default (before any call)
 * is greedy with no biases. Verify always uses greedy with these biases. */
typedef struct { iris_token token; float bias; } iris_bias;
typedef struct {
    float             temperature;
    float             top_p;
    float             min_p;
    int32_t           top_k;
    uint32_t          seed;
    const iris_bias * biases;
    int32_t           n_biases;
} iris_sampling;
iris_status iris_session_set_sampling(iris_session * s, const iris_sampling * p);
/* Test hook: how many replaced on-card token pickers are being kept until a decode succeeds. */
int32_t     iris_session_retired_pickers(const iris_session * s);

/* The whole sequence's memory state (attention KV, SWA, recurrent), as caller-owned bytes.
 * Only for the same model with the same n_ctx, KV type and n_rs_seq. A clean session only. */
size_t      iris_session_snapshot_size(iris_session * s);              /* 0 on error */
iris_status iris_session_snapshot(iris_session * s, uint8_t * dst, size_t cap, size_t * written);
/* Replaces the sequence with `src` and sets n_past (must equal the snapshot's token count).
 * OK: clean. IRIS_E_STATE: the bytes were refused or don't hold n_past tokens; session dirty. */
iris_status iris_session_restore(iris_session * s, const uint8_t * src, size_t n, int32_t n_past);

/* Appends toks[0..n) at n_past, in chunks of n_ubatch; the cancel token is checked between
 * chunks and after every graph node. If `next` is non-NULL (needs n >= 1) samples the token after
 * the last one. Clean session, n_past + n <= n_ctx (else IRIS_E_CONTEXT_FULL, nothing touched). */
iris_status iris_session_prefill(iris_session * s, const iris_token * toks, int32_t n,
                                 iris_cancel * cancel, iris_token * next);
/* Decodes y (the last sampled token, not yet in the sequence) and samples the next. */
iris_status iris_session_step(iris_session * s, iris_token y, iris_cancel * cancel, iris_token * next);
/* Prompt-lookup verify, GREEDY ONLY (temperature <= 0, else IRIS_E_INVALID). Decodes
 * [y, d[0] .. d[n-1]] in one batch (1 <= n, 1 + n <= n_outputs_max, n_past + 1 + n <= n_ctx),
 * applies the biases to every row, takes argmax (first maximum) into targets[0..n] (cap n + 1),
 * sets *accepted to the longest prefix with targets[i] == d[i], and leaves the sequence at exactly
 * n_past_before + *accepted + 1 tokens (rollback done inside, by iris_session_rollback_kind).
 * The caller emits targets[0 .. *accepted]; targets[*accepted] is the new y (not yet decoded). */
iris_status iris_session_verify(iris_session * s, iris_token y, const iris_token * d, int32_t n,
                                iris_cancel * cancel, iris_token * targets, int32_t * accepted);
/* Test hook (needs keep_logits): copies biased logits row `row` of the last decode that produced
 * logits (prefill with next: row 0; step: row 0; verify: rows 0..n) into dst[0..n_vocab).
 * cap must be >= n_vocab. */
iris_status iris_session_last_logits(iris_session * s, int32_t row, float * dst, int32_t cap);

#ifdef __cplusplus
}
#endif

#endif /* IRIS_LLAMA_H */
