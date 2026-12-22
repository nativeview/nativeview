# Self-hosted docs fonts

Subsetted WOFF2 variable fonts generated from the OFL source files in
`packages/tools/export-fonts/assets/` (`InterVariable.ttf` and
`JetBrainsMono-Variable.ttf`). At build time, `nativeview-docs-site build`
copies these WOFF2 files together with `Inter-OFL.txt` and
`JetBrainsMono-OFL.txt` into `<out>/assets/fonts/`.

To regenerate:

```sh
fonttools varLib.instancer packages/tools/export-fonts/assets/InterVariable.ttf \
  wght=400:700 opsz=drop -o /tmp/inter-inst.ttf
pyftsubset /tmp/inter-inst.ttf \
  --output-file=examples/nativeview-docs-site/assets/fonts/inter-latin.woff2 \
  --flavor=woff2 \
  --layout-features='kern,liga,calt,tnum,cv05' \
  --unicodes='U+0020-007E,U+00A0-00FF,U+2010-2027,U+2030-203A,U+2190-2199,U+21B5,U+2318,U+2325,U+232B,U+23CE,U+2713,U+2715'

fonttools varLib.instancer packages/tools/export-fonts/assets/JetBrainsMono-Variable.ttf \
  wght=400:600 -o /tmp/jbm-inst.ttf
pyftsubset /tmp/jbm-inst.ttf \
  --output-file=examples/nativeview-docs-site/assets/fonts/jetbrains-mono-latin.woff2 \
  --flavor=woff2 \
  --layout-features='kern,calt' \
  --unicodes='U+0020-007E,U+00A0-00FF,U+2010-2027,U+2190-2199,U+2713,U+2715,U+29C9'
```
