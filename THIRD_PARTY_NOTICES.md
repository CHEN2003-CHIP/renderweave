# Third-party notices

## DejaVu Sans 2.37

`assets/fonts/DejaVuSans.ttf` is distributed under the DejaVu Fonts license derived
from the Bitstream Vera Fonts license. The complete license text is stored at
`assets/fonts/LICENSE-DejaVu.txt`. The font is embedded for deterministic text
rasterization and is not modified.

## libwebp

The WebP encoder statically links libwebp through `libwebp-sys` and the `webp` Rust
wrapper. libwebp is distributed under the following BSD license:

Copyright (c) 2010, Google Inc. All rights reserved.

Redistribution and use in source and binary forms, with or without modification, are
permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notice, this list of
  conditions and the following disclaimer.
* Redistributions in binary form must reproduce the above copyright notice, this list
  of conditions and the following disclaimer in the documentation and/or other materials
  provided with the distribution.
* Neither the name of Google nor the names of its contributors may be used to endorse
  or promote products derived from this software without specific prior written
  permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY
EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL
THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## Blitz DOM 0.3.0-beta.6

`vendor/blitz-dom` is the upstream `blitz-dom` 0.3.0-beta.6 source, dual-licensed
under MIT or Apache-2.0. The complete upstream MIT and Apache-2.0 license texts are
stored in that directory. RenderWeave's local patch makes inline-SVG serialization for
usvg include Stylo-computed presentation properties; it does not vendor or replace
Stylo or usvg.

## Libre Baskerville and Libre Franklin

The test-only font files under `fixtures/fonts/libre` are distributed under the SIL
Open Font License 1.1. Their complete license texts are stored beside the fonts as
`OFL-LibreBaskerville.txt` and `OFL-LibreFranklin.txt`. The acceptance migration copies
the fonts and licenses into generated test projects; the fonts are not embedded into
the RenderWeave binary.
