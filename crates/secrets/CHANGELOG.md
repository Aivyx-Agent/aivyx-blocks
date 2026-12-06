# Changelog

## 0.1.1

- `resolve` refuses a secret whose value lands in a file path target
  (`Refusal::InPath { secret }`, reason `"path"`), in any scrubbed form.
- `Scrubber::scrub_then_cut`, `cut_scrubbed`, `edge_margin`,
  `strip_leading_fragment` and `Keep`: scrub before capping output, so a value
  cut by the cap leaves no fragment.
- URL prefixes: percent-encoded traversal (`%2e%2e`, `%2f`, `%5c`, any case)
  never matches; paths are decoded before comparing. Hosts ignore a trailing
  dot; a URL with userinfo never matches `hosts` or `url_prefixes`.
- A URL with an encoded `/` or `\` in its path (e.g. GitLab `projects/grp%2Fproj`)
  never matches `url_prefixes`; `Binding::validate` refuses such prefixes
  (`BindingError::UnmatchableUrlPrefix`); bind such APIs with `hosts`.
- `prompt_block` says handles work only in the listed tools and shouldn't be
  copied into notes or memory.
- Docs: base64 forms are standard/url-safe, padded/unpadded; zeroize status.

## 0.1.0

Initial release.
