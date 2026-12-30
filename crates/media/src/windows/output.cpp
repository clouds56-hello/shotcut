#include "bridge.h"
#include <windows.h>
#include <psapi.h>
#include <xaudio2.h>
#include <dwrite_1.h>
#include <d2d1.h>
#include <wincodec.h>
#include <wrl/client.h>
#include <deque>

namespace review {
using Microsoft::WRL::ComPtr;

extern "C" void rv_release(Handle *value) { delete value; }

extern "C" int rv_memory(uint64_t *resident, uint64_t *footprint, uint64_t *compressed) {
  PROCESS_MEMORY_COUNTERS_EX counters{};
  if (!GetProcessMemoryInfo(GetCurrentProcess(), reinterpret_cast<PROCESS_MEMORY_COUNTERS *>(&counters),
                            sizeof counters)) return 0;
  *resident = counters.WorkingSetSize;
  *footprint = counters.PrivateUsage;
  *compressed = 0;
  return 1;
}

namespace {
struct Apartment {
  HRESULT result = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
  ~Apartment() { if (SUCCEEDED(result)) CoUninitialize(); }
};

struct Sound final : Handle {
  Apartment apartment;
  ComPtr<IXAudio2> engine;
  IXAudio2MasteringVoice *output = nullptr;
  IXAudio2SourceVoice *voice = nullptr;
  std::deque<std::vector<float>> pending;
  size_t offset = 0;
  int64_t cursor = 0;
  bool running = false;

  ~Sound() {
    if (voice) voice->DestroyVoice();
    if (output) output->DestroyVoice();
  }

  void reset() {
    if (voice) {
      voice->DestroyVoice();
      voice = nullptr;
    }
    pending.clear();
    cursor = offset = 0;
    running = false;
    if (engine) {
      WAVEFORMATEX fmt{WAVE_FORMAT_IEEE_FLOAT, 2, 48000, 48000 * 8, 8, 32, 0};
      require(SUCCEEDED(engine->CreateSourceVoice(&voice, &fmt)), "Cannot start stereo playback");
    }
  }

  void queue(const float *pcm, uint32_t count) {
    if (voice) {
      XAUDIO2_VOICE_STATE state{};
      voice->GetState(&state, XAUDIO2_VOICE_NOSAMPLESPLAYED);
      // XAudio2 retains each block until it leaves the voice's queue.
      while (pending.size() > state.BuffersQueued) pending.pop_front();
    }
    require(pending.size() < XAUDIO2_MAX_QUEUED_BUFFERS, "Audio queue is full");
    pending.emplace_back(pcm, pcm + count * 2);
    if (voice) {
      XAUDIO2_BUFFER buffer{};
      buffer.pAudioData = reinterpret_cast<const BYTE *>(pending.back().data());
      buffer.AudioBytes = count * 8;
      if (FAILED(voice->SubmitSourceBuffer(&buffer))) {
        pending.pop_back();
        throw std::runtime_error("Cannot schedule preview sound");
      }
    }
  }
};

struct Layout {
  double font_size, line_height, tracking, align;
  uint32_t width, height;
};

std::wstring wide(const char *text) {
  int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text, -1, nullptr, 0);
  require(n > 0, "Invalid text");
  std::wstring result(n, L'\0');
  MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text, -1, result.data(), n);
  result.pop_back();
  return result;
}

// The default Mac face has a metric-compatible Windows counterpart.
// Preserve the requested face for authored PostScript names when installed.
struct Face {
  std::wstring family;
  DWRITE_FONT_WEIGHT weight = DWRITE_FONT_WEIGHT_NORMAL;
  DWRITE_FONT_STYLE style = DWRITE_FONT_STYLE_NORMAL;
  DWRITE_FONT_STRETCH stretch = DWRITE_FONT_STRETCH_NORMAL;
};

bool resolve(IDWriteFactory *factory, const std::wstring &name, Face &face) {
  ComPtr<IDWriteFontCollection> fonts;
  if (FAILED(factory->GetSystemFontCollection(&fonts))) return false;
  UINT32 index = 0;
  BOOL found = false;
  fonts->FindFamilyName(name.c_str(), &index, &found);
  if (found) {
    face.family = name;
    return true;
  }
  if (name == L"HelveticaNeue-Bold" || name == L"HelveticaNeue") {
    face.family = L"Arial";
    if (name == L"HelveticaNeue-Bold") face.weight = DWRITE_FONT_WEIGHT_BOLD;
    return true;
  }
  for (UINT32 i = 0; i < fonts->GetFontFamilyCount(); ++i) {
    ComPtr<IDWriteFontFamily> family;
    if (FAILED(fonts->GetFontFamily(i, &family))) continue;
    for (UINT32 j = 0; j < family->GetFontCount(); ++j) {
      ComPtr<IDWriteFont> font;
      ComPtr<IDWriteLocalizedStrings> names;
      if (FAILED(family->GetFont(j, &font)) ||
          FAILED(font->GetInformationalStrings(DWRITE_INFORMATIONAL_STRING_POSTSCRIPT_NAME, &names, &found)) ||
          !found) continue;
      wchar_t label[512]{};
      if (FAILED(names->GetString(0, label, 512)) || name != label) continue;
      ComPtr<IDWriteLocalizedStrings> families;
      if (FAILED(family->GetFamilyNames(&families)) || FAILED(families->GetString(0, label, 512))) return false;
      face.family = label;
      face.weight = font->GetWeight();
      face.style = font->GetStyle();
      face.stretch = font->GetStretch();
      return true;
    }
  }
  return false;
}
} // namespace

extern "C" void *rv_sound_open(int manual, char *message) {
  return guarded<void *>(message, nullptr, [&] {
    auto sound = std::make_unique<Sound>();
    if (!manual) {
      require(SUCCEEDED(XAudio2Create(&sound->engine)), "Cannot start Windows audio");
      require(SUCCEEDED(sound->engine->CreateMasteringVoice(&sound->output)), "No audio output");
      sound->reset();
    }
    return sound.release();
  });
}

extern "C" int rv_sound_schedule(Sound *sound, const float *pcm, uint32_t count, char *message) {
  return guarded(message, 0, [&] { sound->queue(pcm, count); return 1; });
}

extern "C" int rv_sound_reset(Sound *sound, char *message) {
  return guarded(message, 0, [&] { sound->reset(); return 1; });
}

extern "C" int64_t rv_sound_position(Sound *sound, int start, char *message) {
  return guarded<int64_t>(message, -1, [&]() -> int64_t {
    if (start && !sound->running) {
      if (sound->voice) require(SUCCEEDED(sound->voice->Start()), "Cannot play audio");
      sound->running = true;
    }
    if (!sound->voice) return sound->cursor;
    XAUDIO2_VOICE_STATE state{};
    sound->voice->GetState(&state);
    return state.SamplesPlayed;
  });
}

extern "C" int rv_sound_read(Sound *sound, uint32_t frames, float *out, char *message) {
  return guarded(message, 0, [&] {
    require(!sound->voice && frames <= 4096, "Invalid manual audio read");
    size_t remaining = frames * 2;
    while (remaining && sound->running && !sound->pending.empty()) {
      auto &block = sound->pending.front();
      size_t n = std::min(remaining, block.size() - sound->offset);
      std::copy_n(block.data() + sound->offset, n, out);
      out += n;
      remaining -= n;
      sound->offset += n;
      if (sound->offset == block.size()) {
        sound->pending.pop_front();
        sound->offset = 0;
      }
    }
    std::fill_n(out, remaining, 0.f);
    sound->cursor += frames;
    return 1;
  });
}

extern "C" int rv_title_mask(const char *text, const char *font, const Layout *style, uint8_t *out) {
  return guarded(nullptr, -2, [&] {
    Apartment apartment;
    ComPtr<IDWriteFactory> write;
    if (FAILED(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                   reinterpret_cast<IUnknown **>(write.GetAddressOf())))) return -2;
    Face face;
    if (!resolve(write.Get(), wide(font), face)) return -1;
    std::wstring label = wide(text);
    const auto w = style->width, h = style->height;
    float em = static_cast<float>(style->font_size);
    ComPtr<IDWriteTextLayout> layout;
    DWRITE_TEXT_METRICS metrics{};
    for (int attempt = 0; attempt < 8; ++attempt) {
      ComPtr<IDWriteTextFormat> format;
      if (FAILED(write->CreateTextFormat(face.family.c_str(), nullptr, face.weight, face.style, face.stretch,
                                         em, L"", &format))) return -2;
      format->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
      format->SetTextAlignment(style->align == 0 ? DWRITE_TEXT_ALIGNMENT_LEADING :
                               style->align == 1 ? DWRITE_TEXT_ALIGNMENT_TRAILING : DWRITE_TEXT_ALIGNMENT_CENTER);
      float spacing = static_cast<float>(style->line_height * em);
      format->SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, spacing, spacing * .5f + em * .34f);
      layout.Reset();
      if (FAILED(write->CreateTextLayout(label.data(), static_cast<UINT32>(label.size()), format.Get(),
                                         static_cast<float>(w-2), static_cast<float>(h-2), &layout))) return -2;
      ComPtr<IDWriteTextLayout1> extended;
      if (style->tracking != 0 && SUCCEEDED(layout.As(&extended))) {
        extended->SetCharacterSpacing(0, static_cast<float>(em * style->tracking / style->font_size),
                                      0, {0, static_cast<UINT32>(label.size())});
      }
      if (FAILED(layout->GetMetrics(&metrics))) return -2;
      float fit = std::min((w - 2.f) / metrics.width, (h - 2.f) / metrics.height);
      if (fit >= .9999f) break;
      em *= fit * .999f;
    }
    ComPtr<IWICImagingFactory> imaging;
    ComPtr<IWICBitmap> bitmap;
    ComPtr<ID2D1Factory> factory;
    ComPtr<ID2D1RenderTarget> target;
    if (FAILED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&imaging))) ||
        FAILED(imaging->CreateBitmap(w, h, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap)) ||
        FAILED(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, factory.GetAddressOf()))) return -3;
    auto properties = D2D1::RenderTargetProperties(D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED), 96, 96);
    if (FAILED(factory->CreateWicBitmapRenderTarget(bitmap.Get(), properties, &target))) return -3;
    ComPtr<ID2D1SolidColorBrush> brush;
    if (FAILED(target->CreateSolidColorBrush(D2D1::ColorF(D2D1::ColorF::White), &brush))) return -2;
    target->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    target->BeginDraw();
    target->Clear(D2D1::ColorF(0.f, 0.f, 0.f, 0.f));
    target->DrawTextLayout(D2D1::Point2F(1.f, (h - metrics.height) / 2), layout.Get(), brush.Get(),
                           D2D1_DRAW_TEXT_OPTIONS_NO_SNAP);
    if (FAILED(target->EndDraw())) return -2;
    std::vector<uint8_t> row(4 * w);
    for (uint32_t y = 0; y < h; ++y) {
      WICRect rect{0, static_cast<int>(y), static_cast<int>(w), 1};
      if (FAILED(bitmap->CopyPixels(&rect, 4*w, 4*w, row.data()))) return -2;
      for (uint32_t x = 0; x < w; ++x) out[y*w+x] = row[4*x+3];
    }
    return 1;
  });
}
} // namespace review
