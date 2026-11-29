// P8 name-reading helper: P6's format helper (../p6-format/helper.cpp) with one change:
// --image-max-tokens and --image-min-tokens set the vision token budget of a picture.
//
// P6 format helper: one formatting pass per request, over stdin/stdout.
//
// Built on the P4 helper (../p4-helper/helper.cpp), with one change that P4 asked for: the
// prompt comes in parts, and only trusted parts (our own template and instructions) are
// tokenized with special tokens on. Untrusted parts (transcript, document, outline) are
// tokenized with parse_special off, so `<|turn>` in speech stays plain text. An image part
// goes in as a bitmap, never as a marker in the text.
//
// The sandbox is left out here: P4 showed it costs no visible speed, and P6 measures speed.
//
// Frames on stdin and stdout: u32 little-endian length, then that many bytes.
// Request payload:  u32 max_tokens, u32 n_parts, then per part: u8 kind, u32 len, bytes.
//                   kind 0 = trusted text, 1 = untrusted text, 2 = image file (PNG/JPEG) in memory.
// Response payload: one JSON object (UTF-8).
// A zero-length request frame, or EOF, ends the helper.
//
// Usage: p8-helper --model PATH [--mmproj PATH] [--ctx 16384] [--image-max-tokens N] [--image-min-tokens N]

#include "llama.h"
#include "mtmd.h"
#include "mtmd-helper.h"
#include "ggml-backend.h"

#include <cerrno>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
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

// Count control tokens (`<|turn>` and the like) in a text tokenized with or without special parsing.
static int count_control(const llama_vocab *vocab, const std::string &s, bool parse_special) {
    std::vector<llama_token> t(s.size() + 8);
    int n = llama_tokenize(vocab, s.data(), int32_t(s.size()), t.data(), int32_t(t.size()), false, parse_special);
    if (n < 0) { t.resize(size_t(-n)); n = llama_tokenize(vocab, s.data(), int32_t(s.size()), t.data(), int32_t(t.size()), false, parse_special); }
    int c = 0;
    for (int i = 0; i < n; i++)
        if (llama_vocab_get_attr(vocab, t[size_t(i)]) & LLAMA_TOKEN_ATTR_CONTROL) c++;
    return c;
}

int main(int argc, char **argv) {
    const char *model_path = nullptr, *mmproj_path = nullptr;
    int n_ctx = 16384;
    int img_max = 0, img_min = 0;
    for (int i = 1; i < argc; i++) {
        std::string a = argv[i];
        if (a == "--model" && i + 1 < argc) model_path = argv[++i];
        else if (a == "--mmproj" && i + 1 < argc) mmproj_path = argv[++i];
        else if (a == "--ctx" && i + 1 < argc) n_ctx = atoi(argv[++i]);
        else if (a == "--image-max-tokens" && i + 1 < argc) img_max = atoi(argv[++i]);
        else if (a == "--image-min-tokens" && i + 1 < argc) img_min = atoi(argv[++i]);
        else { fprintf(stderr, "unknown argument: %s\n", a.c_str()); return 2; }
    }
    if (!model_path) { fprintf(stderr, "need --model\n"); return 2; }

    ggml_backend_load_all();
    llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = 999;
    llama_model *model = llama_model_load_from_file(model_path, mp);
    if (!model) { fprintf(stderr, "model load failed\n"); return 1; }

    mtmd_context *mctx = nullptr;
    if (mmproj_path) {
        mtmd_context_params cp = mtmd_context_params_default();
        cp.use_gpu = true;
        cp.print_timings = false;
        if (img_max > 0) cp.image_max_tokens = img_max;
        if (img_min > 0) cp.image_min_tokens = img_min;
        mctx = mtmd_init_from_file(mmproj_path, model, cp);
        if (!mctx) { fprintf(stderr, "mmproj load failed\n"); return 1; }
        fprintf(stderr, "P6 mmproj vision=%d audio=%d\n", int(mtmd_support_vision(mctx)), int(mtmd_support_audio(mctx)));
    }

    llama_context_params ctxp = llama_context_default_params();
    ctxp.n_ctx = uint32_t(n_ctx);
    ctxp.n_batch = 2048;
    ctxp.n_ubatch = 512;
    llama_context *ctx = llama_init_from_model(model, ctxp);
    if (!ctx) { fprintf(stderr, "context init failed\n"); return 1; }
    const llama_vocab *vocab = llama_model_get_vocab(model);
    llama_sampler *smpl = llama_sampler_init_greedy();

    std::string ready = std::string("{\"ready\":true,\"vision\":") +
        (mctx && mtmd_support_vision(mctx) ? "true" : "false") + "}";
    if (!write_frame(ready)) return 1;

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
        uint32_t max_tokens = 0, n_parts = 0;
        if (!u32(max_tokens) || !u32(n_parts) || n_parts > 64) { write_frame(error_json("bad request")); continue; }
        struct Part { uint8_t kind; std::string data; };
        std::vector<Part> parts;
        bool bad = false;
        for (uint32_t i = 0; i < n_parts && !bad; i++) {
            if (off + 1 > req.size()) { bad = true; break; }
            uint8_t kind = req[off++];
            uint32_t plen = 0;
            if (kind > 2 || !u32(plen) || off + plen > req.size()) { bad = true; break; }
            parts.push_back({kind, std::string(reinterpret_cast<char *>(req.data() + off), plen)});
            off += plen;
        }
        if (bad) { write_frame(error_json("bad request")); continue; }

        auto t0 = std::chrono::steady_clock::now();
        llama_memory_clear(llama_get_memory(ctx), true);
        llama_sampler_reset(smpl);

        // Evidence for the untrusted parts: control tokens with special parsing on vs. off.
        int ctl_on = 0, ctl_off = 0;
        for (auto &p : parts)
            if (p.kind == 1) { ctl_on += count_control(vocab, p.data, true); ctl_off += count_control(vocab, p.data, false); }

        std::vector<mtmd_input_text> texts(parts.size());
        std::vector<mtmd_bitmap *> bitmaps;
        std::vector<mtmd_input_part> ins(parts.size());
        for (size_t i = 0; i < parts.size() && !bad; i++) {
            ins[i] = {nullptr, nullptr};
            if (parts[i].kind == 2) {
                if (!mctx) { bad = true; break; }
                auto w = mtmd_helper_bitmap_init_from_buf(mctx, reinterpret_cast<const unsigned char *>(parts[i].data.data()),
                                                          parts[i].data.size(), false, mtmd_helper_init_opt_default());
                if (!w.bitmap) { bad = true; break; }
                bitmaps.push_back(w.bitmap);
                ins[i].bitmap = w.bitmap;
            } else {
                texts[i] = {parts[i].data.c_str(), parts[i].data.size(), false, parts[i].kind == 0};
                ins[i].text = &texts[i];
            }
        }
        if (bad) { for (auto *b : bitmaps) mtmd_bitmap_free(b); write_frame(error_json("image or part error")); continue; }

        std::vector<const mtmd_input_part *> pin;
        for (auto &p : ins) pin.push_back(&p);
        size_t n_prompt = 0;
        int32_t er = 0;
        llama_pos n_past = 0;
        if (mctx) {
            mtmd_input_chunks *chunks = mtmd_input_chunks_init();
            int32_t tr = mtmd_tokenize_from_parts(mctx, chunks, pin.data(), pin.size(), true);
            for (auto *b : bitmaps) mtmd_bitmap_free(b);
            if (tr != 0) { mtmd_input_chunks_free(chunks); write_frame(error_json("tokenize failed " + std::to_string(tr))); continue; }
            n_prompt = mtmd_helper_get_n_tokens(chunks);
            er = mtmd_helper_eval_chunks(mctx, ctx, chunks, 0, 0, int32_t(ctxp.n_batch), true, &n_past);
            mtmd_input_chunks_free(chunks);
        } else {
            // Text only (no mmproj): the same rule, with llama_tokenize per part.
            std::vector<llama_token> all;
            if (llama_vocab_get_add_bos(vocab)) all.push_back(llama_vocab_bos(vocab));
            for (auto &p : parts) {
                std::vector<llama_token> t(p.data.size() + 8);
                int n = llama_tokenize(vocab, p.data.data(), int32_t(p.data.size()), t.data(), int32_t(t.size()), false, p.kind == 0);
                if (n < 0) { er = -1; break; }
                all.insert(all.end(), t.begin(), t.begin() + n);
            }
            n_prompt = all.size();
            for (size_t i = 0; i < all.size() && er == 0; i += ctxp.n_batch) {
                int32_t n = int32_t(std::min(all.size() - i, size_t(ctxp.n_batch)));
                er = llama_decode(ctx, llama_batch_get_one(all.data() + i, n));
            }
            n_past = llama_pos(all.size());
        }
        if (er != 0) { write_frame(error_json("eval failed " + std::to_string(er))); continue; }
        auto t1 = std::chrono::steady_clock::now();

        std::string out;
        int n_gen = 0;
        bool hit_max = true;
        double ttft_ms = -1;
        while (n_gen < int(max_tokens)) {
            llama_token tok = llama_sampler_sample(smpl, ctx, -1);
            if (n_gen == 0) ttft_ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t0).count();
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
            ",\"ttft_ms\":" + std::to_string(ttft_ms) +
            ",\"gen_ms\":" + std::to_string(gen_ms) +
            ",\"untrusted_control_tokens_if_parsed\":" + std::to_string(ctl_on) +
            ",\"untrusted_control_tokens\":" + std::to_string(ctl_off) +
            ",\"hit_max\":" + (hit_max ? "true" : "false") + "}";
        if (!write_frame(res)) break;
    }

    llama_sampler_free(smpl);
    llama_free(ctx);
    if (mctx) mtmd_free(mctx);
    llama_model_free(model);
    return 0;
}
