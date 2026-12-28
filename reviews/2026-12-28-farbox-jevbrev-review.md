# jevbrev code review — 2026-12-28 (farbox burn)

**Scope.** The whole crate at `origin/main` `f68811f` (0.2.0 plus the int spotter, #4/#6): every file in
`src/`, `Cargo.toml`, `tests/golden.rs`, `tests/node/wasm.test.mjs`, and the wasm bindings. Each
finding below has a probe in `tests/review_probes.rs`. A probe asserts the behaviour as it is today,
so it passes now and fails once the finding is fixed. At that point, flip the probe into the fix's
regression test.

**Baseline.**
- `cargo test`: 39 passed (24 unit, 14 golden, 1 doctest).
- `cargo test --test review_probes`: 17 passed. Every finding reproduces.
- `cargo clippy --all-targets`, with and without `--features wasm`: 0 warnings.
- `cargo build --lib --release --target wasm32-unknown-unknown --features wasm`: builds.
- Not run: `node --test tests/node/wasm.test.mjs`. It needs `scripts/build-npm.sh`, which needs the wasm-bindgen CLI.

**Safety.** The crate has `#![forbid(unsafe_code)]`. I found no input that makes it panic:
- Every `toks[0]` / `head[0]` in `parse.rs` is reached only from a non-empty trimmed line, so `take` always yields one token.
- The spotters slice the original text at offsets taken from an ASCII-lower-cased copy, which has the same byte length. Matches always fall on char boundaries.
- The `expect`s guard invariants that can't fail: compiled regex literals, and serialising a `Value`.

## High

### F1. Caller `context` can overwrite jevbrev's own state keys, and `read` trusts them
`frames::state` (`src/frames.rs:39`) copies `context` into `state`, and then `frames` adds its own keys
on top: `candidates*`, `NAME_candidates`, and `given`. `given` is only written when it isn't empty
(`frames.rs:279`). So if the context contains a `given` object, it passes through unchanged. `read`
(`src/read.rs:236`) then reads `state.given` as values the caller supplied. The input comes back
`said` with the context's value, `p: None`, and `complete: true`, even though Jev said the request
does not say it.

A context key like `id_candidates` also passes through whenever jevbrev has no candidates of its own
for that input, so Jev sees a candidates list that jevbrev never built.
- Probes: `f1_context_given_overrides_jev_answers`, `f1b_context_candidates_key_leaks_when_no_candidates`.
- Fix: either reject context keys that collide with the reserved ones (`request`, `given`,
  `candidates`, `candidates_*`, `*_candidates`), or put jevbrev's keys somewhere the context can't reach.

### F2. A pick's value isn't checked against the candidates sent
The non-role path (`read.rs:291`) takes whatever key has the top probability in Jev's answer as the
value. The role path does check its candidates against the file's spotters (`read.rs:153`), but this
path never checks the chosen key against `state.NAME_candidates`. A malformed or hostile answer
(`"delete_everything": 0.99`) becomes `said` and goes straight into `http_call`'s body. That breaks the
crate's own promise that it "never invents or rewrites a value". Separately, a `known` single string
is never checked against a `one:` type (`frames.rs:202`).
- Probes: `f2_pick_outside_the_candidates_is_accepted`, `f2b_known_value_outside_one_of_is_accepted`.
- Fix: when `pick.NAME` was asked, require `choice ∈ state[NAME_candidates]`, and otherwise return
  `unsure`. When a given value is supplied for a `one:` input, require it to be one of the options.

## Medium

### F3. `http_call` trusts `Read.complete`
`out.rs:14` only checks the flag. The CLI (`jevbrev http FILE READ.json`) and the wasm `httpCall`
deserialise a `Read` from caller JSON, so a `Read` with `complete: true` and no inputs produces a call
where `{id}` is still unfilled in the path.
- Probe: `f3_http_call_trusts_a_forged_complete_flag`.
- Fix: recompute completeness from `inputs`, the same way `read` does, and ignore the flag.

### F4. `ask_for` returns `None` ("nothing to ask") when an input is missing
`read.rs:369` uses `?` on `read.inputs.get(..)` and on the deserialisation. The first required input
that is absent or malformed ends the whole function with `None`. That is the same answer it gives for
"complete", so `jevbrev ask` prints `null`.
- Probe: `f4_ask_for_says_nothing_missing_when_an_input_is_absent`.
- Fix: treat a missing or malformed entry as needing to be asked, or return an error.

### F5. `fmt` and `import --into` drop comments in the body
`to_text` keeps only `leading_comments` and `trailing_comments`. Any comment between blocks or inside
an action is silently lost. `leading_comments` also stops at the first blank line, so the second
paragraph of a file header is lost too. `import --into` is documented as keeping a person's words,
and a person's comments are words.
- Probe: `f5_fmt_drops_comments_in_the_body`.
- Fix: attach comments to the next block or line in `parse` (for example, `Action.comments`) and
  write them back out in `to_text`.

### F6. Words that start with `ident.ident` are read as a role
`parse_input` (`parse.rs:242`) treats a first word such as `user.id` as `GROUP.ROLE` whenever both
halves are identifiers. An imported description like "user.id of the owner" becomes role `user.id`
with the words "of the owner". `check` then reports "no role group user" and "has no spotter", which
points away from the real cause. `fmt` can write a file that parses back differently for the same
reason.
- Probe: `f6_words_starting_with_a_dotted_token_become_a_role`.
- Fix: only treat the token as a role when the group exists (this needs a second pass, or role
  groups must be declared before use). Alternatively, give roles an unambiguous marker. When
  importing, escape or reword descriptions that start this way.

### F7. Re-import hides changes to an existing input's type
`merge.rs:62` keeps the old type whenever the words are written. That's the right call for
person-chosen types, but enum values come from the API. A new `EUR` is silently dropped, and
`MergeReport` says nothing.
- Probe: `f11_merge_hides_changed_enum_values`.
- Fix: add a `type_changed` entry to the report whenever the draft's type differs from the kept one.
  At minimum, do this for `one:` value sets.

### F8. Import writes names it can't parse back
`action_name` uses `operationId` verbatim, and parameter and property names are written as they are.
A space in any of them (`"List Items"`) makes the draft's action or input line fail to parse. The
whole draft is then rejected, and `import --into` fails outright instead of `check` reporting one bad
line.
- Probe: `f9_operation_id_with_space_breaks_the_draft`.
- Fix: replace non-identifier characters with `_` (the same way the method_path fallback already
  does) and add a `# renamed from "List Items"` note.

## Low

| # | Finding | Where | Probe |
|---|---|---|---|
| F9 | A tie at exactly 0.5 is read as a confident pick of whichever key comes first. Two equal top probabilities should be `unsure`. | `read.rs:83` | `f7_a_tie_at_threshold_is_a_confident_pick` |
| F10 | Two actions on the same method and path pass `check`, and `openapi` keeps only the last one. | `parse.rs:check`, `out.rs:225` | `f8_openapi_overwrites_actions_sharing_method_and_path` |
| F11 | A `known` value for a role input is accepted and then silently ignored. Either reject it, or use it to fill the role. | `frames.rs:190` | `f10_known_for_a_role_input_is_silently_ignored` |
| F12 | The int spotter drops a minus sign, so `-5` is offered as `5`. | `spot.rs:ints` | `f12_int_spotter_drops_the_sign` |
| F13 | The time spotter cuts decimals: `9.5 hours` offers `9`. Likewise, `9:305` offers `9`. (The `\b` after the hour matches before `.` / `:`.) | `spot.rs:time_re` | `f13_time_spotter_cuts_decimals` |
| F14 | A second `request` line silently replaces the first, while a second `api` line is an error. | `parse.rs:107` | `f14_second_request_line_is_silent` |
| F15 | A change tool's description doubles the full stop when the summary already ends in one (`Move it.. Returns`). | `out.rs:146` | `f15_tool_description_doubles_the_full_stop` |

**Also noted, not probed:**
- `menu` and role questions have no cap on options. `frames` enforces at most 254 for picks only.
- `one:a|b|a` is accepted, and `tools`/`openapi` then emit a JSON Schema `enum` with duplicate items.
- `http_call` emits `int` values as strings (`"1,200"`), while `tools`/`openapi` declare
  `"type": "integer"`. This is documented ("the caller normalises"), but a caller that passes the body
  straight through will fail schema validation.
- `openapi` sets `requestBody.required: true` even when every body input is optional.
- The time schema pattern `^[0-2][0-9]:[0-5][0-9]$` accepts `29:59`.
- Import silently skips `head`, `options` and `trace` operations. It writes a note for skipped
  header and cookie parameters, but not for these.
- The summary diagnostic uses `a.line + 1`, which is the wrong line when a comment sits between the
  action line and its summary.
- In the CLI, a positional argument that starts with `--` (for example a request `"--urgent: move…"`)
  is taken as a flag. A repeated flag silently keeps the last value. `jevbrev read F A - -` reads
  stdin twice, and the second read is empty.
- `yes`/`no` lines with no text are accepted as empty examples.
- `check` doesn't relate kind to method: `read` with `DELETE` passes.

## Suggested order
1. **F1 and F2** are the integrity holes. Both let a value reach the HTTP call that neither the
   request nor Jev supplied.
2. **F3 and F4**: whenever the library is handed a `Read` from outside, recompute from it rather than
   trusting its flags.
3. **F5 and F7**: these are data-loss and silent-drift problems in the round-trip tools that people
   will run over and over.
4. The rest are polish.
