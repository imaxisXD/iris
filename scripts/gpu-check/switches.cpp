// Changes how the engine picks words, over and over, the way cancelled checks do: several changes
// with nothing decoded between them, a change right before the session ends, a cancelled decode.
// session.py can't time those from outside. Built and run by run.sh on the box, with the real
// llama.cpp and Tiny model, on the processor (IRIS_LLAMA_BACKEND_SAMPLING=force).
//   switches <folder of llama's libraries> <model.gguf>
#include "iris_llama.h"

#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>

#define CHECK(x) do { if (!(x)) { std::printf("FAIL switches.cpp:%d: %s (%s)\n", __LINE__, #x, iris_last_error()); std::exit(1); } } while (0)

static iris_model * model = nullptr;

static iris_session * session() {
    iris_session_params p{};
    p.n_ctx = 512; p.n_ubatch = 128; p.n_outputs_max = 8; p.n_threads = 2; p.kv_type = IRIS_KV_F16;
    iris_session * s = nullptr;
    CHECK(iris_session_new(model, &p, &s) == IRIS_OK);
    return s;
}

// As a tone picks (the likeliest word), or as a Fix does (some words made less likely). Here that is
// the word a tone would start with, so the two answers differ and a mixed-up picker shows.
static iris_bias unwanted = {0, -100.0f};
static void pick(iris_session * s, bool fix) {
    iris_sampling p{};
    p.top_p = 1; p.biases = fix ? &unwanted : nullptr; p.n_biases = fix ? 1 : 0;
    CHECK(iris_session_set_sampling(s, &p) == IRIS_OK);
}

static std::vector<iris_token> answer(iris_session * s, const std::vector<iris_token> & prompt) {
    CHECK(iris_session_clear(s) == IRIS_OK);
    std::vector<iris_token> out(1);
    CHECK(iris_session_prefill(s, prompt.data(), (int32_t) prompt.size(), nullptr, &out[0]) == IRIS_OK);
    for (int i = 0; i < 7; i++) {
        iris_token next = 0;
        CHECK(iris_session_step(s, out.back(), nullptr, &next) == IRIS_OK);
        out.push_back(next);
    }
    return out;
}

int main(int argc, char ** argv) {
    std::setvbuf(stdout, nullptr, _IONBF, 0);
    CHECK(argc == 3);
    // llama.cpp's reason, if it ends the process.
    iris_set_log([](int32_t, const char * m, void *) { std::printf("%s", m); }, nullptr, IRIS_LOG_ERROR);
    CHECK(iris_backend_init(argv[1], nullptr, nullptr, 0) == IRIS_OK);
    iris_model_params mp{};
    mp.path = argv[2];
    CHECK(iris_model_load(&mp, &model) == IRIS_OK);
    const std::string text = "The capital of France is Paris. The capital of Italy is";
    std::vector<iris_token> prompt(64);
    const int32_t n = iris_tokenize(model, text.data(), (int32_t) text.size(), true, false, prompt.data(), 64);
    CHECK(n > 0);
    prompt.resize((size_t) n);

    // What each way of picking answers in a session that never changes: what the changes must match.
    std::vector<iris_token> plain[2];
    for (int fix = 0; fix < 2; fix++) {
        iris_session * s = session();
        pick(s, fix);
        plain[fix] = answer(s, prompt);
        if (!fix) { unwanted.token = plain[0][0]; }
        iris_session_free(s);
    }
    CHECK(plain[0][0] != plain[1][0]);

    iris_session * s = session();
    CHECK(answer(s, prompt) == plain[0]);
    CHECK(iris_session_retired_pickers(s) == 0);
    for (int changes = 1; changes <= 5; changes++) {
        static bool fix = false;
        for (int i = 1; i <= changes; i++) {
            fix = !fix;
            pick(s, fix);
            // Every one replaced since the last decode, not just the latest. 0: they aren't used at all.
            CHECK(iris_session_retired_pickers(s) == i);
        }
        if (changes == 3) {
            // A check stopped before it decoded anything: nothing may go yet.
            iris_cancel * stop = iris_cancel_new();
            iris_cancel_fire(stop);
            iris_token next = 0;
            CHECK(iris_session_clear(s) == IRIS_OK);
            CHECK(iris_session_prefill(s, prompt.data(), n, stop, &next) == IRIS_CANCELLED);
            CHECK(iris_session_retired_pickers(s) == changes);
            iris_cancel_free(stop);
        }
        CHECK(answer(s, prompt) == plain[fix]);
        CHECK(iris_session_retired_pickers(s) == 0);
        std::printf("ok   %d change%s, then an answer\n", changes, changes == 1 ? "" : "s in a row");
    }
    iris_session_free(s);

    // The session ends right after a change, or several, with nothing decoded since.
    for (int changes = 1; changes <= 3; changes++) {
        s = session();
        answer(s, prompt);
        for (int i = 1; i <= changes; i++) { pick(s, i % 2); }
        CHECK(iris_session_retired_pickers(s) == changes);
        iris_session_free(s);
    }
    std::printf("ok   ended right after a change\n");
    iris_model_free(model);
}
