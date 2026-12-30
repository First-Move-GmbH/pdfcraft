# Snoopi: sealed web editor

Branch `claude/snoopi-isolation`: a thin layer over upstream. The Cargo feature `snoopi`
(off by default, the normal app is unchanged) removes community and external links and browser
storage, keeps settings in memory, starts in German with centimetres, blocks `window.open`, ignores
`?file=` and `?control`, and runs only inside a same-origin host (`?host=parent`).

`vendor/craft-settings` compiles the browser's localStorage out (vendor/README.md).

Not available in this build: opening links, preferences across visits, and Scan & OCR until the
models are added (below).

## Host messages

As upstream (`pdfcraft:ready/open/save/dirty/failed`), plus `{type: "pdfcraft:request-save"}` from
the same-origin parent: the editor saves and answers with the usual `pdfcraft:save`, then
`pdfcraft:dirty` `false`, also when nothing had changed. F6 / Shift+F6 release the keyboard focus
and post `{type: "pdfcraft:focus-out", backwards: false|true}`.

## Update from upstream

```sh
git remote add upstream https://github.com/storytold/pdfcraft   # once
git fetch upstream && git merge upstream/main                   # on claude/snoopi-isolation
# If the craft-libs `rev` moved, refresh vendor/craft-settings.
export CRAFT_I18N_DIR=/abs/path/craft-i18n           # the commit in craft-i18n.rev
export CRAFT_FONTS_DIR=/abs/path/craft-fonts         # tested: c1db6d1
# trunk 0.21.14, wasm-bindgen 0.2.129 and wasm-opt on PATH
packaging/snoopi/build.sh /abs/out/pdfcraft
cargo xtask models /abs/out/pdfcraft/models          # optional, for Scan & OCR; needs network
packaging/snoopi/sbom.py pdfcraft-web > /abs/out/pdfcraft.cdx.json
node <snoopi>/scripts/ci/check-editor-bundle-isolation.mjs /abs/out/pdfcraft \
  $(sed 's/#.*//' packaging/snoopi/allow-hosts.txt | grep . | sed 's/^/--allow-host=/')
```

Then in a browser: open a PDF with form fields through a host page, fill one, save, and check that
field names and types are unchanged.

`allow-hosts.txt` lists text in the binary that looks like a host and is none, or is a link inside
a third-party message. Every new line needs a review.

## Serving

Content-Security-Policy (tested):

```
default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data: blob:; worker-src 'self' blob:; connect-src 'self'; object-src 'none'; frame-ancestors 'self'; base-uri 'none'; form-action 'none'
```

Serve `.wasm` as `application/wasm`, with gzip or Brotli. Embed with
`sandbox="allow-scripts allow-same-origin allow-downloads"` (no `allow-popups`).
