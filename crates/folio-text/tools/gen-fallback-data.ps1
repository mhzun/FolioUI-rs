$ErrorActionPreference = 'Stop'
$dir = 'G:\Project\00-shared\FolioUI-rs\target\probe'
$out = 'G:\Project\00-shared\FolioUI-rs\crates\folio-text\src\fallback_data.rs'

# —— Scripts.txt ——
$scriptMap = @{
  'Common'='Common'; 'Inherited'='Common'; 'Unknown'='Common'
  'Arabic'='Arabic'; 'Armenian'='Armenian'; 'Bengali'='Bengali'; 'Bopomofo'='Bopomofo'
  'Brahmi'='Brahmi'; 'Braille'='Braille'; 'Buginese'='Buginese'
  'Canadian_Aboriginal'='CanadianAboriginal'; 'Carian'='Carian'; 'Cherokee'='Cherokee'
  'Coptic'='Coptic'; 'Cuneiform'='Cuneiform'; 'Cypriot'='Cypriot'; 'Cyrillic'='Cyrillic'
  'Deseret'='Deseret'; 'Devanagari'='Devanagari'; 'Egyptian_Hieroglyphs'='EgyptianHieroglyphs'
  'Ethiopic'='Ethiopic'; 'Georgian'='Georgian'; 'Glagolitic'='Glagolitic'; 'Gothic'='Gothic'
  'Greek'='Greek'; 'Gujarati'='Gujarati'; 'Gurmukhi'='Gurmukhi'; 'Hangul'='Hangul'; 'Han'='Han'
  'Hebrew'='Hebrew'; 'Hiragana'='Hiragana'; 'Imperial_Aramaic'='ImperialAramaic'
  'Inscriptional_Pahlavi'='InscriptionalPahlavi'; 'Inscriptional_Parthian'='InscriptionalParthian'
  'Javanese'='Javanese'; 'Kannada'='Kannada'; 'Katakana'='Katakana'; 'Kharoshthi'='Kharoshthi'
  'Khmer'='Khmer'; 'Lao'='Lao'; 'Latin'='Latin'; 'Lisu'='Lisu'; 'Lycian'='Lycian'; 'Lydian'='Lydian'
  'Malayalam'='Malayalam'; 'Meetei_Mayek'='MeeteiMayek'; 'Meroitic_Cursive'='MeroiticCursive'
  'Mongolian'='Mongolian'; 'Myanmar'='Myanmar'; 'New_Tai_Lue'='NewTaiLue'; 'Nko'='Nko'
  'Ogham'='Ogham'; 'Ol_Chiki'='OlChiki'; 'Old_Italic'='OldItalic'; 'Old_Persian'='OldPersian'
  'Old_South_Arabian'='OldSouthArabian'; 'Old_Turkic'='Orkhon'; 'Oriya'='Oriya'; 'Orkhon'='Orkhon'; 'Osmanya'='Osmanya'
  'Phags_Pa'='PhagsPa'; 'Runic'='Runic'; 'Shavian'='Shavian'; 'Sinhala'='Sinhala'
  'Sora_Sompeng'='SoraSompeng'; 'Syriac'='Syriac'; 'Tai_Le'='TaiLe'; 'Tamil'='Tamil'
  'Telugu'='Telugu'; 'Thaana'='Thaana'; 'Thai'='Thai'; 'Tibetan'='Tibetan'; 'Tifinagh'='Tifinagh'
  'Vai'='Vai'; 'Yi'='Yi'
}

$scriptRanges = New-Object System.Collections.Generic.List[object]
foreach ($line in [IO.File]::ReadAllLines("$dir\Scripts.txt")) {
  if ($line -match '^\s*#' -or $line.Trim() -eq '') { continue }
  if ($line -match '^([0-9A-Fa-f]{4,6})(?:\.\.([0-9A-Fa-f]{4,6}))?\s*;\s*([A-Za-z_]+)') {
    $start = [Convert]::ToInt32($matches[1], 16)
    $end = if ($matches[2]) { [Convert]::ToInt32($matches[2], 16) } else { $start }
    $name = $matches[3]
    $variant = if ($scriptMap.ContainsKey($name)) { $scriptMap[$name] } else { 'Other' }
    $scriptRanges.Add([pscustomobject]@{ Start = $start; End = $end; Variant = $variant; Name = $name }) | Out-Null
  }
}

# —— Blocks.txt ——
$blocks = New-Object System.Collections.Generic.List[object]
foreach ($line in [IO.File]::ReadAllLines("$dir\Blocks.txt")) {
  if ($line -match '^\s*#' -or $line.Trim() -eq '') { continue }
  if ($line -match '^([0-9A-Fa-f]{4,6})\.\.([0-9A-Fa-f]{4,6})\s*;\s*(.+?)\s*$') {
    $blocks.Add([pscustomobject]@{
      Start = [Convert]::ToInt32($matches[1], 16)
      End = [Convert]::ToInt32($matches[2], 16)
      Name = $matches[3].Trim()
    }) | Out-Null
  }
}

# —— emoji-data.txt ——
$emoji = New-Object System.Collections.Generic.List[object]
$emojiPres = New-Object System.Collections.Generic.List[object]
foreach ($line in [IO.File]::ReadAllLines("$dir\emoji-data.txt")) {
  if ($line -match '^\s*#' -or $line.Trim() -eq '') { continue }
  if ($line -match '^([0-9A-Fa-f]{4,6})(?:\.\.([0-9A-Fa-f]{4,6}))?\s*;\s*([A-Za-z_]+)') {
    $start = [Convert]::ToInt32($matches[1], 16)
    $end = if ($matches[2]) { [Convert]::ToInt32($matches[2], 16) } else { $start }
    switch ($matches[3]) {
      'Emoji' { $emoji.Add(@($start, $end)) | Out-Null }
      'Emoji_Presentation' { $emojiPres.Add(@($start, $end)) | Out-Null }
    }
  }
}

function Merge($ranges) {
  $sorted = $ranges | Sort-Object { $_[0] }
  $outList = New-Object System.Collections.Generic.List[object]
  foreach ($r in $sorted) {
    if ($outList.Count -gt 0) {
      $last = $outList[$outList.Count - 1]
      if ($r[0] -le $last[1] + 1) {
        if ($r[1] -gt $last[1]) { $last[1] = $r[1] }
        continue
      }
    }
    $outList.Add(@($r[0], $r[1])) | Out-Null
  }
  return $outList
}

$emojiMerged = Merge $emoji
$emojiPresMerged = Merge $emojiPres

# —— block → 主导脚本（GetScriptBasedOnUnicodeBlock 的近似）——
$blockScript = New-Object System.Collections.Generic.List[object]
foreach ($b in $blocks) {
  $counts = @{}
  foreach ($sr in $scriptRanges) {
    if ($sr.End -lt $b.Start -or $sr.Start -gt $b.End) { continue }
    if ($sr.Variant -eq 'Common' -or $sr.Variant -eq 'Other') { continue }
    $lo = [Math]::Max($sr.Start, $b.Start)
    $hi = [Math]::Min($sr.End, $b.End)
    $n = $hi - $lo + 1
    if ($counts.ContainsKey($sr.Variant)) { $counts[$sr.Variant] += $n } else { $counts[$sr.Variant] = $n }
  }
  if ($counts.Count -eq 0) { continue }
  $best = ($counts.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 1)
  $blockScript.Add([pscustomobject]@{ Start = $b.Start; End = $b.End; Variant = $best.Key }) | Out-Null
}

# —— Blink 块级开关用到的块 ——
$switchBlocks = @(
  'Emoticons', 'Enclosed Alphanumeric Supplement', 'Playing Cards', 'Miscellaneous Symbols',
  'Miscellaneous Symbols and Arrows', 'Miscellaneous Symbols and Pictographs',
  'Transport and Map Symbols', 'Alchemical Symbols', 'Dingbats', 'Gothic', 'Arrows',
  'Mathematical Operators', 'Miscellaneous Technical', 'Geometric Shapes',
  'Miscellaneous Mathematical Symbols-A', 'Supplemental Arrows-A', 'Supplemental Arrows-B',
  'Miscellaneous Mathematical Symbols-B', 'Supplemental Mathematical Operators',
  'Mathematical Alphanumeric Symbols', 'Arabic Mathematical Alphabetic Symbols',
  'Geometric Shapes Extended'
)
$switchRanges = New-Object System.Collections.Generic.List[object]
foreach ($name in $switchBlocks) {
  $b = $blocks | Where-Object { $_.Name -eq $name } | Select-Object -First 1
  if ($null -eq $b) { throw "block not found: $name" }
  $switchRanges.Add([pscustomobject]@{ Start = $b.Start; End = $b.End; Name = $name }) | Out-Null
}

$sb = New-Object System.Text.StringBuilder
function W($text) { [void]$sb.Append($text); [void]$sb.Append("`n") }

W '//! Blink 字体回退用到的 Unicode 数据表（**生成文件**，不要手改）。'
W '//!'
W '//! 数据来源（Unicode 16）：'
W '//! - `https://www.unicode.org/Public/UCD/latest/ucd/Scripts.txt`'
W '//! - `https://www.unicode.org/Public/UCD/latest/ucd/Blocks.txt`'
W '//! - `https://www.unicode.org/Public/UCD/latest/ucd/emoji/emoji-data.txt`'
W '//!'
W '//! 口径对齐 Chromium：'
W '//! - [`script_of`] 对应 `uscript_getScript`（即 `UCHAR_SCRIPT`）；'
W '//!   未列入 `ScriptToFontMap` 的脚本统一记为 [`Script::Other`]，'
W '//!   与 Blink「脚本没有映射 → 落到 plane 兜底 / lucida sans unicode」一致；'
W '//! - [`block_script_of`] 对应 Blink 的 `unicode::GetScriptBasedOnUnicodeBlock`，'
W '//!   这里按「该块内占比最大的非 Common 脚本」近似；'
W '//! - [`switch_block_of`] 只覆盖 `GetFontBasedOnUnicodeBlock` 用到的块。'
W ''
W '/// 脚本（只保留 Chromium `ScriptToFontMap` 里出现的脚本 + Common / Other）。'
W '#[derive(Clone, Copy, PartialEq, Eq, Debug)]'
W 'pub(crate) enum Script {'
W '    Common,'
W '    Other,'
$variants = ($scriptMap.Values | Where-Object { $_ -ne 'Common' } | Sort-Object -Unique)
foreach ($v in $variants) { W "    $v," }
W '}'
W ''
W '/// `GetFontBasedOnUnicodeBlock` 用到的 Unicode 块。'
W '#[derive(Clone, Copy, PartialEq, Eq, Debug)]'
W 'pub(crate) enum SwitchBlock {'
W '    MonoEmoji,'
W '    Symbol,'
W '    Math,'
W '}'
W ''
W '/// `(起始码点, 结束码点, 脚本)`，按起始码点升序、无重叠。'
W 'pub(crate) const SCRIPT_RANGES: &[(u32, u32, Script)] = &['
foreach ($sr in ($scriptRanges | Sort-Object Start)) {
  W ("    (0x{0:X}, 0x{1:X}, Script::{2})," -f $sr.Start, $sr.End, $sr.Variant)
}
W '];'
W ''
W '/// `(块起始, 块结束, 主导脚本)`，按起始码点升序、无重叠。'
W 'pub(crate) const BLOCK_SCRIPT_RANGES: &[(u32, u32, Script)] = &['
foreach ($bs in ($blockScript | Sort-Object Start)) {
  W ("    (0x{0:X}, 0x{1:X}, Script::{2})," -f $bs.Start, $bs.End, $bs.Variant)
}
W '];'
W ''
W '/// `(块起始, 块结束, 块级开关类别)`，按起始码点升序、无重叠。'
W 'pub(crate) const SWITCH_BLOCK_RANGES: &[(u32, u32, SwitchBlock)] = &['
foreach ($b in ($switchRanges | Sort-Object Start)) {
  $kind = if ($b.Name -in @('Emoticons', 'Enclosed Alphanumeric Supplement')) { 'MonoEmoji' }
          elseif ($b.Name -in @('Playing Cards', 'Miscellaneous Symbols', 'Miscellaneous Symbols and Arrows',
                                'Miscellaneous Symbols and Pictographs', 'Transport and Map Symbols',
                                'Alchemical Symbols', 'Dingbats', 'Gothic')) { 'Symbol' }
          else { 'Math' }
  W ("    (0x{0:X}, 0x{1:X}, SwitchBlock::{2}), // {3}" -f $b.Start, $b.End, $kind, $b.Name)
}
W '];'
W ''
W '/// `Emoji` 属性的码点区间（合并后）。'
W 'pub(crate) const EMOJI_RANGES: &[(u32, u32)] = &['
foreach ($r in $emojiMerged) { W ("    (0x{0:X}, 0x{1:X})," -f $r[0], $r[1]) }
W '];'
W ''
W '/// `Emoji_Presentation` 属性的码点区间（合并后）。'
W 'pub(crate) const EMOJI_PRESENTATION_RANGES: &[(u32, u32)] = &['
foreach ($r in $emojiPresMerged) { W ("    (0x{0:X}, 0x{1:X})," -f $r[0], $r[1]) }
W '];'
W ''
W 'fn in_ranges(ranges: &[(u32, u32)], code: u32) -> bool {'
W '    ranges'
W '        .binary_search_by(|&(start, end)| {'
W '            if code < start {'
W '                std::cmp::Ordering::Greater'
W '            } else if code > end {'
W '                std::cmp::Ordering::Less'
W '            } else {'
W '                std::cmp::Ordering::Equal'
W '            }'
W '        })'
W '        .is_ok()'
W '}'
W ''
W 'fn lookup<T: Copy>(ranges: &[(u32, u32, T)], code: u32) -> Option<T> {'
W '    ranges'
W '        .binary_search_by(|&(start, end, _)| {'
W '            if code < start {'
W '                std::cmp::Ordering::Greater'
W '            } else if code > end {'
W '                std::cmp::Ordering::Less'
W '            } else {'
W '                std::cmp::Ordering::Equal'
W '            }'
W '        })'
W '        .ok()'
W '        .map(|index| ranges[index].2)'
W '}'
W ''
W '/// `UCHAR_EMOJI`。'
W 'pub(crate) fn is_emoji(code: u32) -> bool {'
W '    in_ranges(EMOJI_RANGES, code)'
W '}'
W ''
W '/// `UCHAR_EMOJI_PRESENTATION`。'
W 'pub(crate) fn is_emoji_presentation(code: u32) -> bool {'
W '    in_ranges(EMOJI_PRESENTATION_RANGES, code)'
W '}'
W ''
W '/// ICU `uscript_getScript`（未映射脚本记为 [`Script::Other`]）。'
W 'pub(crate) fn script_of(code: u32) -> Script {'
W '    lookup(SCRIPT_RANGES, code).unwrap_or(Script::Common)'
W '}'
W ''
W '/// Blink `unicode::GetScriptBasedOnUnicodeBlock` 的近似。'
W 'pub(crate) fn block_script_of(code: u32) -> Script {'
W '    lookup(BLOCK_SCRIPT_RANGES, code).unwrap_or(Script::Common)'
W '}'
W ''
W '/// `GetFontBasedOnUnicodeBlock` 的块分类。'
W 'pub(crate) fn switch_block_of(code: u32) -> Option<SwitchBlock> {'
W '    lookup(SWITCH_BLOCK_RANGES, code)'
W '}'

[IO.File]::WriteAllText($out, $sb.ToString(), (New-Object System.Text.UTF8Encoding($false)))
"wrote $out ($((Get-Item $out).Length) bytes)"
"scripts=$($scriptRanges.Count) blocks=$($blocks.Count) blockScript=$($blockScript.Count) emoji=$($emojiMerged.Count) emojiPres=$($emojiPresMerged.Count) switch=$($switchRanges.Count)"
