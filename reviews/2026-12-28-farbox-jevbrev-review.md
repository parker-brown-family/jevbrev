# jevbrev code review — 2026-12-28 (farbox burn)

**Scope.** The whole crate at `origin/main` `f68811f` (0.2.0 plus the int spotter, #4/#6): every file in
`src/`, `Cargo.toml`, `tests/golden.rs`, `tests/node/wasm.test.mjs`, and the wasm bindings. Each
finding below has a probe in `tests/review_probes.rs`. A probe asserts the behaviour as it is today,
so it passes now and fails once the finding is fixed. At that point, flip the probe into the fix's
regression test.

**Baseline.**
- `cargo test`: 39 passed (24 unit, 14 golden, 1 doctest).
- `cargo test --test review_probes`: 17 passed. Every finding reproduces. After the second pass
  (below): 31 passed, and the 14 S-probes reproduce too.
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

## Second pass

A second start-to-end read of all twelve files in `src/`, at the same commit, done separately from
the first. It looked for what the F-list misses. `cargo test` passes 56 tests: 24 unit, 14 golden,
31 probes and 1 doctest. `cargo clippy --all-targets` reports 0 warnings. Each S-finding has a
probe named `sN_…` in `tests/review_probes.rs`, using the same convention as the F-probes.

### Medium

#### S1. A summary starting with `#` is read as a comment, and swallows the next line
`parse` skips any line whose trimmed text starts with `#` (`parse.rs:73`), and that includes the
indented summary line. `import` falls back to the first line of `description` when an operation
has no `summary` (`import.rs:145`). In real OpenAPI documents that line is often a Markdown heading
(`# List items`). The draft's summary line becomes a comment. The first input row (`q?  str  what
to search for`) then becomes the summary, and that input is gone. `check` doesn't report the lost
input. A hand-written summary like `#1 priority orders` has the same problem, and `fmt` writes it
back out unchanged, so the file never parses the way it was written.
- Probe: `s1_markdown_heading_summary_swallows_the_first_input`.
- Fix: in an action block, read the first indented line as the summary even if it starts with `#`.
  In `import`, strip leading `#`s from the heading.

#### S2. A role answer below the threshold reads `unsaid`, not `unsure`
In the role path, `read.rs:172` drops a candidate whose top role is below `THRESHOLD` (`continue`).
If no other candidate claims the input, it reads `unsaid`, which means the request doesn't say it.
The module docs and `State::Unsure` say an unclear answer is `unsure`, and the non-role path does
return `unsure` for a weak pick (`read.rs:323`). So "move Mondays to Tuesday", with `Tuesday` at
0.45 for `moves_to`, tells the caller the person never gave a new weekday. `ask_for` then asks for
it as missing, when it should ask to confirm `Tuesday`.
- Probe: `s2_low_confidence_role_answer_reads_unsaid`.
- Fix: record a candidate below the threshold as a weak claim on the inputs its top role fills. An
  input with only weak claims is `unsure`, and those spans go in `claims`.

#### S3. Import lets path-level parameters override the operation's own
`import.rs:155` lists the path item's `parameters` first and the operation's second, and the
duplicate check at `import.rs:175` keeps the first. OpenAPI 3 says the operation-level parameter
overrides the path-level one. So an operation's more specific description, `required` and schema
are thrown away for the shared one.
- Probe: `s3_path_level_parameter_overrides_operation_level`.
- Fix: chain the operation's parameters first, and match duplicates on `(name, in)` as the spec does.

#### S4. A body property that shadows a path parameter is written twice
The duplicate check covers parameters only. `PUT /items/{id}` with `id` in the path and in the body
schema writes two `id` rows, and the draft fails `check` with "input id declared twice". Many REST
APIs are shaped like this. The path value is the one the call uses.
- Probe: `s4_body_property_shadowing_a_path_param_is_written_twice`.
- Fix: skip a body property already taken by a path or query parameter, and add a note
  (`# id is also in the body; the path value is used`).

#### S5. `ask_for` returns `None` while the read is incomplete, because `unasked` is skipped
This is separate from F4. `ask_for` deliberately skips `unasked` inputs (`read.rs:371`). When the
only gaps are `unasked`, it returns `None`, which is also what it returns for a complete read.
`jevbrev ask` prints `null` for both. A caller that loops "ask until null, then `http`" stops and
then fails in `http_call`.
- Probe: `s6_ask_for_is_none_while_incomplete_from_unasked`.
- Fix: return a distinct value for "retry the call", such as `{ "retry": ["id"] }`, or document
  that `null` means "nothing to ask the person" and that `complete` decides whether to call.

### Low

| # | Finding | Where | Probe |
|---|---|---|---|
| S6 | Jev's Noul says the request does *not* say it, but the pick answer is missing: the input reads `unasked`. The Noul alone settles `unsaid`. | `read.rs:298` | `s7_unsaid_noul_with_missing_pick_reads_unasked` |
| S7 | One non-numeric probability (`"reschedule": "n/a"`) makes `top_choice` drop the whole answer (`v.as_f64()?`), so a 0.97 pick reads `unasked`. In a role group, one bad answer marks every input in the group `unasked`. | `read.rs:85` | `s8_one_bad_probability_discards_the_answer` |
| S8 | A `known` *list* for a `one:` input replaces the file's options, so Jev is offered values the file never allowed (`delete_all`). This is the list form of F2b. | `frames.rs:202` | `s9_known_list_replaces_one_of_options` |
| S9 | Two actions with the same summary pass `check`, so call 1 has two identical options and Jev can't tell them apart. | `parse.rs:check` | `s10_duplicate_summaries_pass_check` |
| S10 | An empty `info.title` writes `api   URL`, which doesn't parse, so the whole draft is refused instead of getting `?`. | `import.rs:112` | `s5_empty_title_makes_the_draft_unparseable` |
| S11 | The date spotter misses plural weekdays (`Mondays`): the closing `\b` won't match before the `s`. The weekday spotter allows `s?`. | `spot.rs:46` | `s11_date_spotter_misses_plural_weekdays` |
| S12 | The time spotter offers `1` from `1,200`, though its comment says "never part of a longer number". `,` is missing from the excluded set after the hour. | `spot.rs:30` | `s12_time_spotter_cuts_a_thousands_number` |
| S13 | `Mon`, `Tue`, `Thu` and other weekday abbreviations are not spotted, so "from Mon to Tue" offers no candidates and both inputs read `unsaid`. | `spot.rs:21` | `s13_weekday_abbreviations_are_not_spotted` |
| S14 | `normalise` doesn't merge `3pm`, `3 pm` and `3:00pm`, so two candidates for the same time conflict and the input reads `unsure`. | `spot.rs:145` | `s14_normalise_splits_one_time_into_two_values` |

### Design and code quality (not probed)
- **`Read.inputs` is `Map<String, Value>`, not `Map<String, InputRead>`.** `read` serialises each
  `InputRead` into a `Value`, and then `read` (`complete`), `ask_for` and `http_call` deserialise
  it again, 4 round trips in all. Because the type allows anything, F3 and F4 are possible: a
  `Read` can hold entries that aren't reads at all. A typed map removes the round trips and turns
  malformed caller JSON into a deserialisation error at the boundary (`jevbrev http`, wasm
  `httpCall`).
- **Dead arm.** `frames.rs:201` (`Some(Value::String(_)) => continue`) can't be reached, because
  the same case `continue`s at `frames.rs:191`.
- **Path values aren't encoded.** `http_call` returns raw spans in `path_values`, and the date
  spotter's spans contain `/` (`11/20`). The docs leave path filling to the caller, but a caller
  that does `path.replace("{day}", v)` gets `/days/11/20`. A `url` field built with
  percent-encoded path values would make the safe choice the easy one.
- Key collision: an input named `candidates` and a role group named `candidates` (with a second
  group) both write `state.candidates_candidates`.
- Two role inputs in one action that name the same role and type always get the same value, and
  `check` allows it.
- `merge` keeps the old `api` line unless its base is `?`, so a changed server URL or title never
  reaches `MergeReport`.
- The `action_name` fallback collapses `__` only once, so `/a/{b}/{c}` gives `post_a_b__c`.

## Suggested order
1. **F1 and F2 (with S8)** are the integrity holes. Each lets a value reach the HTTP call that
   neither the request nor Jev supplied.
2. **F3, F4 and S5**: whenever the library is handed a `Read` from outside, recompute from it rather
   than trusting its flags. A typed `Read.inputs` fixes most of this.
3. **S1, S3 and S4**: import produces wrong or unusable drafts from common real-world OpenAPI. S1
   loses an input without any error.
4. **S2**: the role path reports weak answers as absent, so the person is asked the wrong question.
5. **F5 and F7**: these are data-loss and silent-drift problems in the round-trip tools that people
   will run over and over.
6. The rest are polish.
