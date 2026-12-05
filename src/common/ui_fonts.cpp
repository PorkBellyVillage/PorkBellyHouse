#include "common/ui_fonts.hpp"

#include <cmath>
#include <algorithm>
#include <cstdio>

#include "common/i18n.hpp"
#include "common/ui_name_fonts.hpp"
#include "fusion_pixel.hpp"

namespace lh::ui {
namespace {

// In the order of the files in kFusionPixel. Every language but these three uses the Latin one.
enum Face { SimplifiedChinese, Japanese, Korean, Latin };

Face FaceOf(std::string_view language) {
  return language == "ja" ? Japanese : language == "zh-Hans" ? SimplifiedChinese : language == "ko" ? Korean : Latin;
}

AppFonts* g_active = nullptr;   // the one Apply() ran on last (each app has one)
float g_scale = 1.f;

// spacing: extra pixels between letters (ImGui doesn't scale it, so it's chosen per scale).
void MergeFusionPixel(ImFontAtlas& atlas, Face face, int spacing) {
  const auto& file = embedded::kFusionPixel[face];
  ImFontConfig cfg;
  cfg.MergeMode = true;
  cfg.PixelSnapH = true;
  cfg.OversampleH = cfg.OversampleV = 1;
  cfg.FontDataOwnedByAtlas = false;  // The embedded bytes live for the entire process.
  std::snprintf(cfg.Name, sizeof(cfg.Name), "%s", file.name);
  // A little air between the letters: at 12 px they read tight.
  cfg.GlyphExtraAdvanceX = static_cast<float>(spacing);
  atlas.AddFontFromMemoryTTF(const_cast<unsigned char*>(file.data), static_cast<int>(file.size), 12.f, &cfg);
}

}  // namespace

ImFont* AppFonts::Get(std::string_view language, float scale) {
  const Face face = FaceOf(language);
  const bool integerScale = std::fabs(scale - std::round(scale)) < 0.01f;
  const int spacing = std::max(1, static_cast<int>(std::floor(scale + 0.01f)));   // 1 px up to 150 %, 2 at 200 %
  ImFont*& font = fonts_[{face, integerScale, spacing}];
  if (font) return font;

  ImFontAtlas& atlas = *ImGui::GetIO().Fonts;
  // Proggy only sets the sizes (13 px, so 26 and 39 for titles): every character comes from Fusion Pixel's 12 px
  // glyphs merged into it, drawn at 12/13 of the size, so 12, 24 and 36 px, where they stay sharp.
  static const ImWchar kNone[] = {1, IM_UNICODE_CODEPOINT_MAX, 0};
  ImFontConfig base;
  base.SizePixels = 13.f;
  base.PixelSnapH = true;
  base.GlyphExcludeRanges = kNone;
  if (integerScale) {
    base.OversampleH = base.OversampleV = 1;
    font = atlas.AddFontDefaultBitmap(&base);
  } else {
    font = atlas.AddFontDefaultVector(&base);
  }

  // ImGui takes the first font containing each glyph.
  // For Simplified Chinese on Windows, use system Microsoft YaHei uniformly so every Hanzi and Latin
  // character shares one crisp, consistent face without mixing pixel and vector glyphs.
  bool mergedSystemZh = false;
#ifdef _WIN32
  if (face == SimplifiedChinese) {
    const auto msyh = platform::FsPath(platform::Env("WINDIR")) / "Fonts" / "msyh.ttc";
    std::error_code ec;
    if (std::filesystem::is_regular_file(msyh, ec)) {
      ImFontConfig zhCfg;
      zhCfg.MergeMode = true;
      zhCfg.PixelSnapH = true;
      zhCfg.OversampleH = 2;
      zhCfg.OversampleV = 2;
      zhCfg.SizePixels = 14.5f;
      zhCfg.Flags = ImFontFlags_NoLoadError;
      const auto utf8 = msyh.u8string();
      mergedSystemZh = atlas.AddFontFromFileTTF(reinterpret_cast<const char*>(utf8.c_str()), 0.0f, &zhCfg) != nullptr;
    }
  }
#endif
  if (!mergedSystemZh) MergeFusionPixel(atlas, face, spacing);
  MergeTrackerNameFonts(atlas);
  return font;
}

void AppFonts::Apply() {
  i18n::Poll();  // Apply language changes from this app and other running apps before ImGui binds its font.
  const float scale = ImGui::GetStyle().FontScaleMain;
  ImGui::GetIO().FontDefault = Get(i18n::Language(), scale);
  // The picker's faces too, made here rather than mid-frame.
  for (const auto& [code, name] : i18n::Available()) Get(code, scale);
  g_active = this;
  g_scale = scale;
}

ImFont* LanguageFont(std::string_view language) { return g_active ? g_active->Get(language, g_scale) : nullptr; }

}  // namespace lh::ui
