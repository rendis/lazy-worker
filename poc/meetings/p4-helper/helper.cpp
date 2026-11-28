// P4 model helper: links llama.cpp (libllama + libmtmd) and talks only over stdin/stdout.
//
// It opens no file by name for the models: the parent passes the open model files as
// inherited file descriptors. Logs go to stderr (a pipe from the parent).
//
// Frames on stdin and stdout: u32 little-endian length, then that many bytes.
// Request payload:  u32 max_tokens, u32 prompt_len, prompt (UTF-8, may hold the media marker),
//                   u32 media_len, media (a WAV file in memory, or empty).
// Response payload: one JSON object (UTF-8).
// A zero-length request frame, or EOF, ends the helper.
//
// Usage: p4-helper --model-fd N --mmproj-fd M [--backend-dir DIR] [--ctx 8192]
//                  [--net-test] [--read-test PATH]...   (the last two are test only)

#include "llama.h"
#include "mtmd.h"
#include "mtmd-helper.h"
#include "ggml-backend.h"

#include <arpa/inet.h>
#include <cerrno>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fcntl.h>
#include <netdb.h>
#include <string>
#include <sys/socket.h>
#include <unistd.h>
#include <vector>

static bool read_all(int fd, void *buf, size_t n) {
    auto *p = static_cast<unsigned char *>(buf);
    while (n > 0) {
        ssize_t r = read(fd, p, n);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return false;
        p += r;
        n -= size_t(r);
    }
    return true;
}

static bool write_all(int fd, const void *buf, size_t n) {
    auto *p = static_cast<const unsigned char *>(buf);
    while (n > 0) {
        ssize_t r = write(fd, p, n);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return false;
        p += r;
        n -= size_t(r);
    }
    return true;
}

static bool write_frame(const std::string &s) {
    uint32_t n = uint32_t(s.size());
    return write_all(1, &n, 4) && write_all(1, s.data(), s.size());
}

static std::string json_str(const std::string &s) {
    std::string o = "\"";
    for (unsigned char c : s) {
        switch (c) {
            case '"': o += "\\\""; break;
            case '\\': o += "\\\\"; break;
            case '\n': o += "\\n"; break;
            case '\r': o += "\\r"; break;
            case '\t': o += "\\t"; break;
            default:
                if (c < 0x20) { char b[8]; snprintf(b, sizeof b, "\\u%04x", c); o += b; }
                else o += char(c);
        }
    }
    return o + "\"";
}

static std::string error_json(const std::string &msg) { return "{\"error\":" + json_str(msg) + "}"; }

// Test only: show that the sandbox refuses the network and writes outside it.
static void net_test() {
    int s = socket(AF_INET, SOCK_STREAM, 0);
    if (s < 0) {
        fprintf(stderr, "NETTEST socket: failed errno=%d (%s)\n", errno, strerror(errno));
    } else {
        sockaddr_in a{};
        a.sin_family = AF_INET;
        a.sin_port = htons(443);
        inet_pton(AF_INET, "1.1.1.1", &a.sin_addr);
        int r = connect(s, reinterpret_cast<sockaddr *>(&a), sizeof a);
        if (r == 0) fprintf(stderr, "NETTEST connect 1.1.1.1:443: CONNECTED\n");
        else fprintf(stderr, "NETTEST connect 1.1.1.1:443: failed errno=%d (%s)\n", errno, strerror(errno));
        close(s);
    }
    addrinfo hints{}, *res = nullptr;
    hints.ai_socktype = SOCK_STREAM;
    int g = getaddrinfo("one.one.one.one", "443", &hints, &res);
    if (g == 0) {
        char ip[64] = "?";
        if (res->ai_family == AF_INET)
            inet_ntop(AF_INET, &reinterpret_cast<sockaddr_in *>(res->ai_addr)->sin_addr, ip, sizeof ip);
        fprintf(stderr, "NETTEST dns one.one.one.one: RESOLVED %s\n", ip);
        freeaddrinfo(res);
    } else {
        fprintf(stderr, "NETTEST dns one.one.one.one: failed rc=%d (%s)\n", g, gai_strerror(g));
    }
    int u = socket(AF_INET, SOCK_DGRAM, 0);
    if (u >= 0) {
        sockaddr_in a{};
        a.sin_family = AF_INET;
        a.sin_port = htons(53);
        inet_pton(AF_INET, "1.1.1.1", &a.sin_addr);
        ssize_t r = sendto(u, "x", 1, 0, reinterpret_cast<sockaddr *>(&a), sizeof a);
        if (r == 1) fprintf(stderr, "NETTEST udp sendto 1.1.1.1:53: SENT\n");
        else fprintf(stderr, "NETTEST udp sendto 1.1.1.1:53: failed errno=%d (%s)\n", errno, strerror(errno));
        close(u);
    } else {
        fprintf(stderr, "NETTEST udp socket: failed errno=%d (%s)\n", errno, strerror(errno));
    }
    int f = open("/private/tmp/p4-helper-write-test", O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (f >= 0) { fprintf(stderr, "NETTEST write /private/tmp: CREATED\n"); close(f); unlink("/private/tmp/p4-helper-write-test"); }
    else fprintf(stderr, "NETTEST write /private/tmp: failed errno=%d (%s)\n", errno, strerror(errno));
}

int main(int argc, char **argv) {
    int model_fd = -1, mmproj_fd = -1, n_ctx = 8192;
    const char *backend_dir = nullptr;
    bool do_net_test = false;
    for (int i = 1; i < argc; i++) {
        std::string a = argv[i];
        if (a == "--model-fd" && i + 1 < argc) model_fd = atoi(argv[++i]);
        else if (a == "--mmproj-fd" && i + 1 < argc) mmproj_fd = atoi(argv[++i]);
        else if (a == "--backend-dir" && i + 1 < argc) backend_dir = argv[++i];
        else if (a == "--ctx" && i + 1 < argc) n_ctx = atoi(argv[++i]);
        else if (a == "--net-test") do_net_test = true;
        else if (a == "--read-test" && i + 1 < argc) {  // test only: can the helper open this path?
            int f = open(argv[++i], O_RDONLY);
            if (f >= 0) { fprintf(stderr, "READTEST %s: OPENED\n", argv[i]); close(f); }
            else fprintf(stderr, "READTEST %s: failed errno=%d (%s)\n", argv[i], errno, strerror(errno));
        }
        else { fprintf(stderr, "unknown argument: %s\n", a.c_str()); return 2; }
    }
    if (do_net_test) net_test();
    if (model_fd < 0 || mmproj_fd < 0) { fprintf(stderr, "need --model-fd and --mmproj-fd\n"); return 2; }

    // Homebrew's ggml loads its CPU and Metal backends with dlopen.
    if (backend_dir) ggml_backend_load_all_from_path(backend_dir);
    else ggml_backend_load_all();
    for (size_t i = 0; i < ggml_backend_dev_count(); i++) {
        ggml_backend_dev_t d = ggml_backend_dev_get(i);
        fprintf(stderr, "P4 device %zu: %s (%s)\n", i, ggml_backend_dev_name(d), ggml_backend_dev_description(d));
    }

    llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = 999;
    FILE *mf = fdopen(model_fd, "rb");
    if (!mf) { fprintf(stderr, "fdopen model fd: %s\n", strerror(errno)); return 1; }
    llama_model *model = llama_model_load_from_file_ptr(mf, mp);
    if (!model) { fprintf(stderr, "model load failed\n"); return 1; }

    char mmproj_path[32];
    snprintf(mmproj_path, sizeof mmproj_path, "/dev/fd/%d", mmproj_fd);
    mtmd_context_params cp = mtmd_context_params_default();
    cp.use_gpu = true;
    cp.print_timings = false;
    mtmd_context *mctx = mtmd_init_from_file(mmproj_path, model, cp);
    if (!mctx) { fprintf(stderr, "mmproj load from %s failed\n", mmproj_path); return 1; }
    fprintf(stderr, "P4 mmproj loaded from %s, audio=%d\n", mmproj_path, int(mtmd_support_audio(mctx)));

    llama_context_params ctxp = llama_context_default_params();
    ctxp.n_ctx = uint32_t(n_ctx);
    ctxp.n_batch = 2048;
    llama_context *ctx = llama_init_from_model(model, ctxp);
    if (!ctx) { fprintf(stderr, "context init failed\n"); return 1; }
    const llama_vocab *vocab = llama_model_get_vocab(model);
    llama_sampler *smpl = llama_sampler_init_greedy();  // temperature 0, as P1 asks llama-server.

    if (!write_frame("{\"ready\":true}")) return 1;

    for (;;) {
        uint32_t len = 0;
        if (!read_all(0, &len, 4) || len == 0) break;
        std::vector<unsigned char> req(len);
        if (!read_all(0, req.data(), len)) break;
        size_t off = 0;
        auto u32 = [&](uint32_t &v) {
            if (off + 4 > req.size()) return false;
            memcpy(&v, req.data() + off, 4);
            off += 4;
            return true;
        };
        uint32_t max_tokens = 0, plen = 0, alen = 0;
        if (!u32(max_tokens) || !u32(plen) || off + plen > req.size()) { write_frame(error_json("bad request")); continue; }
        std::string prompt(reinterpret_cast<char *>(req.data() + off), plen);
        off += plen;
        if (!u32(alen) || off + alen > req.size()) { write_frame(error_json("bad request")); continue; }
        const unsigned char *media = req.data() + off;

        auto t0 = std::chrono::steady_clock::now();
        llama_memory_clear(llama_get_memory(ctx), true);
        llama_sampler_reset(smpl);

        mtmd_bitmap *bmp = nullptr;
        if (alen > 0) {
            auto w = mtmd_helper_bitmap_init_from_buf(mctx, media, alen, false, mtmd_helper_init_opt_default());
            bmp = w.bitmap;
            if (!bmp) { write_frame(error_json("media decode failed")); continue; }
        }
        mtmd_input_text txt{prompt.c_str(), prompt.size(), true, true};
        mtmd_input_chunks *chunks = mtmd_input_chunks_init();
        const mtmd_bitmap *bmps[1] = {bmp};
        int32_t tr = mtmd_tokenize(mctx, chunks, &txt, bmp ? bmps : nullptr, bmp ? 1 : 0);
        if (bmp) mtmd_bitmap_free(bmp);
        if (tr != 0) { mtmd_input_chunks_free(chunks); write_frame(error_json("tokenize failed " + std::to_string(tr))); continue; }
        size_t n_prompt = mtmd_helper_get_n_tokens(chunks);
        llama_pos n_past = 0;
        int32_t er = mtmd_helper_eval_chunks(mctx, ctx, chunks, 0, 0, int32_t(ctxp.n_batch), true, &n_past);
        mtmd_input_chunks_free(chunks);
        if (er != 0) { write_frame(error_json("eval failed " + std::to_string(er))); continue; }
        auto t1 = std::chrono::steady_clock::now();

        std::string out;
        int n_gen = 0;
        bool hit_max = true;
        while (n_gen < int(max_tokens)) {
            llama_token tok = llama_sampler_sample(smpl, ctx, -1);
            if (llama_vocab_is_eog(vocab, tok)) { hit_max = false; break; }
            char piece[256];
            int n = llama_token_to_piece(vocab, tok, piece, sizeof piece, 0, false);
            if (n > 0) out.append(piece, size_t(n));
            n_gen++;
            llama_batch b = llama_batch_get_one(&tok, 1);
            if (llama_decode(ctx, b) != 0) { out += "[decode error]"; break; }
        }
        auto t2 = std::chrono::steady_clock::now();
        double prompt_ms = std::chrono::duration<double, std::milli>(t1 - t0).count();
        double gen_ms = std::chrono::duration<double, std::milli>(t2 - t1).count();
        std::string res = "{\"text\":" + json_str(out) +
            ",\"n_prompt\":" + std::to_string(n_prompt) +
            ",\"n_gen\":" + std::to_string(n_gen) +
            ",\"prompt_ms\":" + std::to_string(prompt_ms) +
            ",\"gen_ms\":" + std::to_string(gen_ms) +
            ",\"hit_max\":" + (hit_max ? "true" : "false") + "}";
        if (!write_frame(res)) break;
    }

    llama_sampler_free(smpl);
    llama_free(ctx);
    mtmd_free(mctx);
    llama_model_free(model);
    return 0;
}
