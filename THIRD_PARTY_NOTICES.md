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

## Blitz DOM and Blitz Paint 0.3.0-beta.6

`vendor/blitz-dom` and `vendor/blitz-paint` are the corresponding upstream 0.3.0-beta.6
sources, dual-licensed under MIT or Apache-2.0. Complete upstream license texts are
stored in both directories. RenderWeave's DOM patch makes inline-SVG serialization for
usvg include Stylo-computed presentation properties and restores bridged text-anchor
values. The paint patch emits regular tiled gradients through anyrender Pattern brushes
and keeps a bounded fallback for irregular tiling. It does not vendor Stylo or usvg.

## anyrender_vello_cpu 0.19.0

`vendor/anyrender_vello_cpu` is the corresponding upstream 0.19.0 crate, dual-licensed
under MIT or Apache-2.0; both complete license texts are stored beside the source. The
local patch enables Vello's single-node filter adapter and stops double-applying the
anyrender filter region as an extra clip. Vello's filter layer already derives its own
source bounds; the redundant clip previously removed the upper part of filtered CSS
elements. The patch changes no upstream rendering primitive and keeps the optional
`filters` feature explicitly selected by `renderweave-web`.

## Libre Baskerville, Libre Franklin and Inter

The test-only font files under `fixtures/fonts/libre` are distributed under the SIL
Open Font License 1.1. Their complete license texts are stored beside the fonts as
`OFL-LibreBaskerville.txt` and `OFL-LibreFranklin.txt`. The acceptance migration copies
the fonts and licenses into generated test projects; the fonts are not embedded into
the RenderWeave binary.

The seven Inter v21 files under `fixtures/fonts/inter` use the same SIL Open Font
License 1.1; the complete text is in `OFL-Inter.txt`. They are likewise test-only
assets and are not compiled into the product binary.

The three Playfair Display v40 files under `fixtures/fonts/playfair-display` also use
the SIL Open Font License 1.1; the complete text is in `OFL-PlayfairDisplay.txt`.

## sysinfo 0.40.5

RenderWeave links the `sysinfo` crate to read a point-in-time operating-system memory
snapshot. It is distributed under the MIT License:

Copyright (c) 2015 Guillaume Gomez

Permission is hereby granted, free of charge, to any person obtaining a copy of this
software and associated documentation files (the "Software"), to deal in the Software
without restriction, including without limitation the rights to use, copy, modify,
merge, publish, distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice shall be included in all copies
or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT
HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF
CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR
THE USE OR OTHER DEALINGS IN THE SOFTWARE.
