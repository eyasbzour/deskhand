deskhand uses ideas and some rewritten code from two projects, both under the MIT License.

## Windows-MCP (client setup for UI Automation, check for the lock screen)

MIT License

Copyright (c) 2025 JEOMON GEORGE

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Cua Driver (owning the last input before asking for the focus, shortcuts through menus and buttons)

MIT License

Copyright (c) 2025 Cua AI, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Rust libraries

`Cargo.lock` names these libraries. Not all of them end up in `bin/deskhand.exe`, because some are only for other systems or for building. Each page has the source code, unchanged, with its license text.

| Library | License |
| --- | --- |
| [adler2 2.0.1](https://crates.io/crates/adler2/2.0.1) | 0BSD OR MIT OR Apache-2.0 |
| [ahash 0.8.17](https://crates.io/crates/ahash/0.8.17) | MIT OR Apache-2.0 |
| [autocfg 1.5.2](https://crates.io/crates/autocfg/1.5.2) | Apache-2.0 OR MIT |
| [base64 0.22.1](https://crates.io/crates/base64/0.22.1) | MIT OR Apache-2.0 |
| [bitflags 2.13.2](https://crates.io/crates/bitflags/2.13.2) | MIT OR Apache-2.0 |
| [block-buffer 0.10.4](https://crates.io/crates/block-buffer/0.10.4) | MIT OR Apache-2.0 |
| [bumpalo 3.20.4](https://crates.io/crates/bumpalo/3.20.4) | MIT OR Apache-2.0 |
| [bytemuck 1.25.2](https://crates.io/crates/bytemuck/1.25.2) | Zlib OR Apache-2.0 OR MIT |
| [byteorder-lite 0.1.0](https://crates.io/crates/byteorder-lite/0.1.0) | Unlicense OR MIT |
| [bytes 1.12.2](https://crates.io/crates/bytes/1.12.2) | MIT |
| [castaway 0.2.4](https://crates.io/crates/castaway/0.2.4) | MIT |
| [cfg-if 1.0.5](https://crates.io/crates/cfg-if/1.0.5) | MIT OR Apache-2.0 |
| [compact_str 0.10.0](https://crates.io/crates/compact_str/0.10.0) | MIT |
| [const-random 0.1.20](https://crates.io/crates/const-random/0.1.20) | MIT OR Apache-2.0 |
| [const-random-macro 0.1.18](https://crates.io/crates/const-random-macro/0.1.18) | MIT OR Apache-2.0 |
| [cpufeatures 0.2.17](https://crates.io/crates/cpufeatures/0.2.17) | MIT OR Apache-2.0 |
| [crc32fast 1.5.6](https://crates.io/crates/crc32fast/1.5.6) | MIT OR Apache-2.0 |
| [crunchy 0.2.4](https://crates.io/crates/crunchy/0.2.4) | MIT |
| [crypto-common 0.1.7](https://crates.io/crates/crypto-common/0.1.7) | MIT OR Apache-2.0 |
| [csv 1.4.0](https://crates.io/crates/csv/1.4.0) | Unlicense/MIT |
| [csv-core 0.1.13](https://crates.io/crates/csv-core/0.1.13) | Unlicense/MIT |
| [data-encoding 2.11.1](https://crates.io/crates/data-encoding/2.11.1) | MIT |
| [digest 0.10.7](https://crates.io/crates/digest/0.10.7) | MIT OR Apache-2.0 |
| [equivalent 1.0.3](https://crates.io/crates/equivalent/1.0.3) | Apache-2.0 OR MIT |
| [fdeflate 0.3.7](https://crates.io/crates/fdeflate/0.3.7) | MIT OR Apache-2.0 |
| [flate2 1.1.11](https://crates.io/crates/flate2/1.1.11) | MIT OR Apache-2.0 |
| [foldhash 0.2.0](https://crates.io/crates/foldhash/0.2.0) | Zlib |
| [futures-core 0.3.34](https://crates.io/crates/futures-core/0.3.34) | MIT OR Apache-2.0 |
| [futures-task 0.3.34](https://crates.io/crates/futures-task/0.3.34) | MIT OR Apache-2.0 |
| [futures-util 0.3.34](https://crates.io/crates/futures-util/0.3.34) | MIT OR Apache-2.0 |
| [generic-array 0.14.7](https://crates.io/crates/generic-array/0.14.7) | MIT |
| [getrandom 0.3.4](https://crates.io/crates/getrandom/0.3.4) | MIT OR Apache-2.0 |
| [getrandom 0.4.4](https://crates.io/crates/getrandom/0.4.4) | MIT OR Apache-2.0 |
| [hashbrown 0.17.2](https://crates.io/crates/hashbrown/0.17.2) | MIT OR Apache-2.0 |
| [http 1.6.0](https://crates.io/crates/http/1.6.0) | MIT OR Apache-2.0 |
| [httparse 1.10.1](https://crates.io/crates/httparse/1.10.1) | MIT OR Apache-2.0 |
| [image 0.25.10](https://crates.io/crates/image/0.25.10) | MIT OR Apache-2.0 |
| [indexmap 2.15.0](https://crates.io/crates/indexmap/2.15.0) | Apache-2.0 OR MIT |
| [itoa 1.0.19](https://crates.io/crates/itoa/1.0.19) | MIT OR Apache-2.0 |
| [js-sys 0.3.108](https://crates.io/crates/js-sys/0.3.108) | MIT OR Apache-2.0 |
| [libc 0.2.192](https://crates.io/crates/libc/0.2.192) | MIT OR Apache-2.0 |
| [log 0.4.35](https://crates.io/crates/log/0.4.35) | MIT OR Apache-2.0 |
| [memchr 2.8.4](https://crates.io/crates/memchr/2.8.4) | Unlicense OR MIT |
| [miniz_oxide 0.8.9](https://crates.io/crates/miniz_oxide/0.8.9) | MIT OR Zlib OR Apache-2.0 |
| [miniz_oxide 0.9.1](https://crates.io/crates/miniz_oxide/0.9.1) | MIT OR Zlib OR Apache-2.0 |
| [moxcms 0.8.2](https://crates.io/crates/moxcms/0.8.2) | BSD-3-Clause OR Apache-2.0 |
| [num-traits 0.2.19](https://crates.io/crates/num-traits/0.2.19) | MIT OR Apache-2.0 |
| [once_cell 1.21.4](https://crates.io/crates/once_cell/1.21.4) | MIT OR Apache-2.0 |
| [pin-project-lite 0.2.19](https://crates.io/crates/pin-project-lite/0.2.19) | Apache-2.0 OR MIT |
| [png 0.18.1](https://crates.io/crates/png/0.18.1) | MIT OR Apache-2.0 |
| [portable-atomic 1.15.0](https://crates.io/crates/portable-atomic/1.15.0) | Apache-2.0 OR MIT |
| [ppv-lite86 0.2.21](https://crates.io/crates/ppv-lite86/0.2.21) | MIT OR Apache-2.0 |
| [proc-macro2 1.0.112](https://crates.io/crates/proc-macro2/1.0.112) | MIT OR Apache-2.0 |
| [pxfm 0.2.4](https://crates.io/crates/pxfm/0.2.4) | BSD-3-Clause OR Apache-2.0 |
| [quote 1.0.47](https://crates.io/crates/quote/1.0.47) | MIT OR Apache-2.0 |
| [r-efi 5.3.0](https://crates.io/crates/r-efi/5.3.0) | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| [r-efi 7.2.0](https://crates.io/crates/r-efi/7.2.0) | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| [rand 0.9.5](https://crates.io/crates/rand/0.9.5) | MIT OR Apache-2.0 |
| [rand_chacha 0.9.0](https://crates.io/crates/rand_chacha/0.9.0) | MIT OR Apache-2.0 |
| [rand_core 0.9.5](https://crates.io/crates/rand_core/0.9.5) | MIT OR Apache-2.0 |
| [rhai 1.28.0](https://crates.io/crates/rhai/1.28.0) | MIT OR Apache-2.0 |
| [rhai_codegen 3.3.0](https://crates.io/crates/rhai_codegen/3.3.0) | MIT OR Apache-2.0 |
| [rustversion 1.0.23](https://crates.io/crates/rustversion/1.0.23) | MIT OR Apache-2.0 |
| [ryu 1.0.23](https://crates.io/crates/ryu/1.0.23) | Apache-2.0 OR BSL-1.0 |
| [serde 1.0.230](https://crates.io/crates/serde/1.0.230) | MIT OR Apache-2.0 |
| [serde_core 1.0.230](https://crates.io/crates/serde_core/1.0.230) | MIT OR Apache-2.0 |
| [serde_derive 1.0.230](https://crates.io/crates/serde_derive/1.0.230) | MIT OR Apache-2.0 |
| [serde_json 1.0.157](https://crates.io/crates/serde_json/1.0.157) | MIT OR Apache-2.0 |
| [sha1 0.10.7](https://crates.io/crates/sha1/0.10.7) | MIT OR Apache-2.0 |
| [simd-adler32 0.3.10](https://crates.io/crates/simd-adler32/0.3.10) | MIT |
| [slab 0.4.12](https://crates.io/crates/slab/0.4.12) | MIT |
| [smallvec 1.16.7](https://crates.io/crates/smallvec/1.16.7) | MIT OR Apache-2.0 |
| [smartstring 1.0.1](https://crates.io/crates/smartstring/1.0.1) | MPL-2.0+ |
| [static_assertions 1.1.0](https://crates.io/crates/static_assertions/1.1.0) | MIT OR Apache-2.0 |
| [syn 2.0.119](https://crates.io/crates/syn/2.0.119) | MIT OR Apache-2.0 |
| [syn 3.0.10](https://crates.io/crates/syn/3.0.10) | MIT OR Apache-2.0 |
| [thin-vec 0.2.21](https://crates.io/crates/thin-vec/0.2.21) | MIT OR Apache-2.0 |
| [thiserror 2.0.27](https://crates.io/crates/thiserror/2.0.27) | MIT OR Apache-2.0 |
| [thiserror-impl 2.0.27](https://crates.io/crates/thiserror-impl/2.0.27) | MIT OR Apache-2.0 |
| [tiny-keccak 2.0.2](https://crates.io/crates/tiny-keccak/2.0.2) | CC0-1.0 |
| [tokio 1.55.1](https://crates.io/crates/tokio/1.55.1) | MIT |
| [tungstenite 0.28.0](https://crates.io/crates/tungstenite/0.28.0) | MIT OR Apache-2.0 |
| [typenum 1.20.1](https://crates.io/crates/typenum/1.20.1) | MIT OR Apache-2.0 |
| [unicode-ident 1.0.27](https://crates.io/crates/unicode-ident/1.0.27) | (MIT OR Apache-2.0) AND Unicode-3.0 |
| [utf-8 0.7.6](https://crates.io/crates/utf-8/0.7.6) | MIT OR Apache-2.0 |
| [version_check 0.9.5](https://crates.io/crates/version_check/0.9.5) | MIT/Apache-2.0 |
| [wasip2 1.0.4+wasi-0.2.12](https://crates.io/crates/wasip2/1.0.4+wasi-0.2.12) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| [wasm-bindgen 0.2.131](https://crates.io/crates/wasm-bindgen/0.2.131) | MIT OR Apache-2.0 |
| [wasm-bindgen-macro 0.2.131](https://crates.io/crates/wasm-bindgen-macro/0.2.131) | MIT OR Apache-2.0 |
| [wasm-bindgen-macro-support 0.2.131](https://crates.io/crates/wasm-bindgen-macro-support/0.2.131) | MIT OR Apache-2.0 |
| [wasm-bindgen-shared 0.2.131](https://crates.io/crates/wasm-bindgen-shared/0.2.131) | MIT OR Apache-2.0 |
| [web-time 1.1.0](https://crates.io/crates/web-time/1.1.0) | MIT OR Apache-2.0 |
| [windows 0.62.2](https://crates.io/crates/windows/0.62.2) | MIT OR Apache-2.0 |
| [windows-collections 0.3.2](https://crates.io/crates/windows-collections/0.3.2) | MIT OR Apache-2.0 |
| [windows-core 0.62.2](https://crates.io/crates/windows-core/0.62.2) | MIT OR Apache-2.0 |
| [windows-future 0.3.2](https://crates.io/crates/windows-future/0.3.2) | MIT OR Apache-2.0 |
| [windows-implement 0.60.2](https://crates.io/crates/windows-implement/0.60.2) | MIT OR Apache-2.0 |
| [windows-interface 0.59.3](https://crates.io/crates/windows-interface/0.59.3) | MIT OR Apache-2.0 |
| [windows-link 0.2.1](https://crates.io/crates/windows-link/0.2.1) | MIT OR Apache-2.0 |
| [windows-numerics 0.3.1](https://crates.io/crates/windows-numerics/0.3.1) | MIT OR Apache-2.0 |
| [windows-result 0.4.1](https://crates.io/crates/windows-result/0.4.1) | MIT OR Apache-2.0 |
| [windows-strings 0.5.1](https://crates.io/crates/windows-strings/0.5.1) | MIT OR Apache-2.0 |
| [windows-threading 0.2.1](https://crates.io/crates/windows-threading/0.2.1) | MIT OR Apache-2.0 |
| [wit-bindgen 0.57.1](https://crates.io/crates/wit-bindgen/0.57.1) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| [zerocopy 0.8.66](https://crates.io/crates/zerocopy/0.8.66) | BSD-2-Clause OR Apache-2.0 OR MIT |
| [zerocopy-derive 0.8.66](https://crates.io/crates/zerocopy-derive/0.8.66) | BSD-2-Clause OR Apache-2.0 OR MIT |
| [zlib-rs 0.6.10](https://crates.io/crates/zlib-rs/0.6.10) | Zlib |
| [zmij 1.0.23](https://crates.io/crates/zmij/1.0.23) | MIT |
| [zune-core 0.5.6](https://crates.io/crates/zune-core/0.5.6) | MIT OR Apache-2.0 OR Zlib |
| [zune-jpeg 0.5.19](https://crates.io/crates/zune-jpeg/0.5.19) | MIT OR Apache-2.0 OR Zlib |
