//! Review probes (burn/farbox-jevbrev-review). Each test asserts the behaviour the review
//! found TODAY, so it passes on the code as reviewed. When a finding is fixed, its probe fails:
//! flip the assertion into the regression test for the fix. See reviews/2026-12-28-farbox-jevbrev-review.md.

use serde_json::{Map, Value, json};

const ONE: &str = "api X  https://x.example\n\nread find  GET /items/{id}\n  Find an item\n  id  str  which item\n";
const HOURS: &str = "api X  https://x.example\n\nchange hours  POST /hours\n  Change the opening hours\n  existing  one:keep|reschedule  whether bookings outside the new hours are kept or rescheduled\n";

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

/// F1: a `context` key named `given` passes through into call 2's state, and `read` then treats
/// it as a caller-given value: the input reads `said` with the context's value, whatever Jev answered.
#[test]
fn f1_context_given_overrides_jev_answers() {
    let b = jevbrev::load(ONE).unwrap();
    let ctx = obj(json!({ "given": { "id": "spoofed" } }));
    let call2 = jevbrev::frames(&b, "find", "show me the blue mug", None, Some(&ctx)).unwrap();
    assert!(call2["questions"]["said.id"].is_object(), "the question is still asked");
    // Jev says the request does NOT say the id.
    let answers = json!({ "said.id": { "type": "noul", "noul": 0.02 } });
    let r = jevbrev::read(&b, "find", &call2, &answers).unwrap();
    assert_eq!(r.inputs["id"]["state"], "said");
    assert_eq!(r.inputs["id"]["value"], "spoofed");
    assert!(r.complete);
}

/// F1b: a context key that collides with a candidates key also leaks, and Jev sees it.
#[test]
fn f1b_context_candidates_key_leaks_when_no_candidates() {
    let b = jevbrev::load(ONE).unwrap();
    let ctx = obj(json!({ "id_candidates": ["x1", "x2"] }));
    let call2 = jevbrev::frames(&b, "find", "show me the blue mug", None, Some(&ctx)).unwrap();
    assert!(call2["questions"].get("pick.id").is_none());
    assert_eq!(call2["state"]["id_candidates"], json!(["x1", "x2"]));
}

/// F2: the pick's chosen key is taken as the value without checking it was one of the
/// candidates sent. The role path checks its candidates; this path does not.
#[test]
fn f2_pick_outside_the_candidates_is_accepted() {
    let b = jevbrev::load(HOURS).unwrap();
    let call2 = jevbrev::frames(&b, "hours", "close at 4 and keep anyone booked", None, None).unwrap();
    let answers = json!({
        "said.existing": { "type": "noul", "noul": 0.95 },
        "pick.existing": { "type": "choice", "probabilities": { "delete_everything": 0.99 } }
    });
    let r = jevbrev::read(&b, "hours", &call2, &answers).unwrap();
    assert_eq!(r.inputs["existing"]["value"], "delete_everything");
    assert!(r.complete);
    let call = jevbrev::http_call(&b, &r).unwrap();
    assert_eq!(call["body"]["existing"], "delete_everything");
}

/// F2b: a `known` single value is not checked against a `one:` type either.
#[test]
fn f2b_known_value_outside_one_of_is_accepted() {
    let b = jevbrev::load(HOURS).unwrap();
    let known = obj(json!({ "existing": "delete_everything" }));
    let call2 = jevbrev::frames(&b, "hours", "anything", Some(&known), None).unwrap();
    let r = jevbrev::read(&b, "hours", &call2, &json!({})).unwrap();
    assert_eq!(r.inputs["existing"]["value"], "delete_everything");
    assert!(r.complete);
}

/// F3: `http_call` trusts the `complete` flag of a `Read` it is handed (the CLI and wasm
/// deserialise it from caller JSON), so it builds a call with the path parameter missing.
#[test]
fn f3_http_call_trusts_a_forged_complete_flag() {
    let b = jevbrev::load(ONE).unwrap();
    let r = jevbrev::Read { action: "find".into(), inputs: Map::new(), complete: true };
    let call = jevbrev::http_call(&b, &r).unwrap();
    assert_eq!(call["path"], "/items/{id}");
    assert_eq!(call["path_values"], json!({}));
}

/// F4: `ask_for` answers "nothing to ask" (None) when a required input is absent from the read.
#[test]
fn f4_ask_for_says_nothing_missing_when_an_input_is_absent() {
    let b = jevbrev::load(ONE).unwrap();
    let r = jevbrev::Read { action: "find".into(), inputs: Map::new(), complete: false };
    assert_eq!(jevbrev::ask_for(&b, &r), None);
}

/// F5: `fmt` (and `import --into`, which uses the same writer) drops every comment that is not
/// in the leading or trailing block, and leading comments after a blank line.
#[test]
fn f5_fmt_drops_comments_in_the_body() {
    let text = "# header\n\n# second header paragraph\napi X  https://x.example\n\n# why find exists\nread find  GET /items/{id}\n  Find an item\n  # the id is the SKU\n  id  str  which item\n";
    let b = jevbrev::parse(text).unwrap();
    let out = jevbrev::to_text(&b, &jevbrev::fmt::leading_comments(text));
    assert!(out.contains("# header"));
    assert!(!out.contains("second header paragraph"));
    assert!(!out.contains("why find exists"));
    assert!(!out.contains("the id is the SKU"));
}

/// F6: words that begin with `ident.ident` are read as a role, so an ordinary description such
/// as `user.id of the owner` (common in imported OpenAPI) becomes role `user.id`.
#[test]
fn f6_words_starting_with_a_dotted_token_become_a_role() {
    let t = "api X  https://x.example\n\nread find  GET /items\n  Find items\n  owner  str  user.id of the owner\n";
    let b = jevbrev::parse(t).unwrap();
    let i = b.actions[0].input("owner").unwrap();
    assert_eq!(i.role, Some(("user".into(), "id".into())));
    assert_eq!(i.words.as_deref(), Some("of the owner"));
}

/// F7: a 50/50 tie is read as a confident answer for whichever key comes first.
#[test]
fn f7_a_tie_at_threshold_is_a_confident_pick() {
    let b = jevbrev::load(ONE).unwrap();
    let ans = json!({ "action": { "probabilities": { "find": 0.5, "none_of_these": 0.5 } } });
    assert_eq!(
        jevbrev::read_action(&b, &ans),
        jevbrev::ActionPick::Action { action: "find".into(), p: 0.5 }
    );
}

/// F8: two actions on the same method and path load, and `openapi` keeps only the last.
#[test]
fn f8_openapi_overwrites_actions_sharing_method_and_path() {
    let t = "api X  https://x.example\n\nread a  GET /items\n  List items\n\nread b  GET /items\n  Search items\n";
    let b = jevbrev::load(t).unwrap();
    let doc = jevbrev::openapi(&b);
    assert_eq!(doc["paths"]["/items"]["get"]["operationId"], "b");
}

/// F9: an operationId with a space makes the whole import draft unparseable (and so
/// `import --into` fails outright) instead of a `check` problem on one line.
#[test]
fn f9_operation_id_with_space_breaks_the_draft() {
    let doc = r#"{"openapi":"3.1.0","info":{"title":"S"},"servers":[{"url":"https://s.example"}],
      "paths":{"/a":{"get":{"operationId":"List Items","summary":"List"}}}}"#;
    let draft = jevbrev::import_openapi(doc, "s.json").unwrap();
    assert!(jevbrev::parse(&draft).is_err());
    let existing = "api S  https://s.example\n\nread x  GET /x\n  X it\n";
    assert!(jevbrev::import_into(doc, "s.json", existing, "s.brev").is_err());
}

/// F10: a `known` value for a role input is accepted and silently ignored.
#[test]
fn f10_known_for_a_role_input_is_silently_ignored() {
    let t = "api X  https://x.example\nroles g\n  from  the {kind} it moves from\n  to  the {kind} it moves to\n\nchange m  POST /m\n  Move it\n  a  weekday  g.from  which day it moves from\n  b  weekday  g.to  which day it moves to\n";
    let b = jevbrev::load(t).unwrap();
    let known = obj(json!({ "a": "Monday" }));
    let call2 = jevbrev::frames(&b, "m", "move it to Friday", Some(&known), None).unwrap();
    assert!(call2["state"].get("given").is_none());
}

/// F11: a re-import that changes an enum's values keeps the old values and does not report it.
#[test]
fn f11_merge_hides_changed_enum_values() {
    let existing = "api S  https://s.example\n\nchange pay  POST /pay\n  Pay a bill\n  currency  one:CAD|USD  which currency to pay in\n";
    let doc = r#"{"openapi":"3.1.0","info":{"title":"S"},"servers":[{"url":"https://s.example"}],
      "paths":{"/pay":{"post":{"operationId":"pay","requestBody":{"content":{"application/json":{"schema":
        {"type":"object","required":["currency"],"properties":{"currency":{"type":"string","enum":["CAD","USD","EUR"]}}}}}}}}}}"#;
    let (text, report) = jevbrev::import_into(doc, "s.json", existing, "s.brev").unwrap();
    assert!(text.contains("one:CAD|USD "));
    assert!(!text.contains("EUR"));
    assert_eq!(report, jevbrev::MergeReport::default());
}

/// F12: the int spotter drops a minus sign, so "-5" is offered as the value "5".
#[test]
fn f12_int_spotter_drops_the_sign() {
    let s: Vec<String> = jevbrev::spot::spot(&jevbrev::Type::Int, "adjust stock by -5")
        .into_iter()
        .map(|x| x.text)
        .collect();
    assert_eq!(s, ["5"]);
}

/// F13: the time spotter cuts a decimal: "9.5 hours" offers "9" as a time.
#[test]
fn f13_time_spotter_cuts_decimals() {
    let s: Vec<String> = jevbrev::spot::spot(&jevbrev::Type::Time, "it takes 9.5 hours")
        .into_iter()
        .map(|x| x.text)
        .collect();
    assert_eq!(s, ["9"]);
}

/// F14: a second `request` line silently replaces the first, though a second `api` line is an error.
#[test]
fn f14_second_request_line_is_silent() {
    let t = "api X  https://x.example\nrequest  first\nrequest  second\n\nread find  GET /items/{id}\n  Find an item\n  id  str  which item\n";
    let b = jevbrev::load(t).unwrap();
    assert_eq!(b.request.as_deref(), Some("second"));
}

/// F15: a summary ending in a full stop gets a doubled one in change tool descriptions.
#[test]
fn f15_tool_description_doubles_the_full_stop() {
    let t = "api X  https://x.example\n\nchange m  POST /m\n  Move it.\n";
    let b = jevbrev::load(t).unwrap();
    let tools = jevbrev::tools(&b, "anthropic").unwrap();
    assert!(tools[0]["description"].as_str().unwrap().starts_with("Move it.. Returns"));
}

// ---------------------------------------------------------------------------------------------
// Second pass (S-findings). Same convention: each probe asserts today's behaviour.
// ---------------------------------------------------------------------------------------------

const MOVE: &str = "api X  https://x.example\n\nroles s\n  now       the {kind} it is on now\n  moves_to  the {kind} it should move to\n\nchange m  POST /m\n  Move it\n  from  weekday  s.now       which weekday it is on now\n  to    weekday  s.moves_to  which weekday it should move to\n";

fn texts(ty: jevbrev::Type, s: &str) -> Vec<String> {
    jevbrev::spot::spot(&ty, s).into_iter().map(|x| x.text).collect()
}

/// S1: an OpenAPI description whose first line is a Markdown heading becomes a summary line
/// starting with `#`, which `parse` reads as a comment. The first input row then becomes the
/// summary and the input disappears.
#[test]
fn s1_markdown_heading_summary_swallows_the_first_input() {
    let doc = r##"{"openapi":"3.0.0","info":{"title":"S"},"servers":[{"url":"https://s.example"}],
      "paths":{"/items":{"get":{"operationId":"list_items","description":"# List items\nReturns items.",
        "parameters":[{"name":"q","in":"query","schema":{"type":"string"},"description":"what to search for"}]}}}}"##;
    let draft = jevbrev::import_openapi(doc, "s.json").unwrap();
    let b = jevbrev::parse(&draft).unwrap();
    let a = &b.actions[0];
    assert!(a.summary.as_deref().unwrap().starts_with("q?"), "the input row is the summary");
    assert!(a.inputs.is_empty(), "and the input is gone");
}

/// S2: a role question answered below the threshold is dropped, so its input reads `unsaid`
/// ("the request does not say it") instead of `unsure`. The non-role path gives `unsure`.
#[test]
fn s2_low_confidence_role_answer_reads_unsaid() {
    let b = jevbrev::load(MOVE).unwrap();
    let call2 = jevbrev::frames(&b, "m", "move Mondays to Tuesday", None, None).unwrap();
    let answers = json!({
        "role.0": { "probabilities": { "now": 0.9, "moves_to": 0.1 } },
        "role.1": { "probabilities": { "moves_to": 0.45, "now": 0.40 } },
    });
    let r = jevbrev::read(&b, "m", &call2, &answers).unwrap();
    assert_eq!(r.inputs["from"]["state"], "said");
    assert_eq!(r.inputs["to"]["state"], "unsaid");
}

/// S3: import puts path-level parameters before operation-level ones and keeps the first of a
/// name, so a path-level parameter overrides the operation's. OpenAPI 3 says the reverse.
#[test]
fn s3_path_level_parameter_overrides_operation_level() {
    let doc = r##"{"openapi":"3.0.0","info":{"title":"S"},"servers":[{"url":"https://s.example"}],
      "paths":{"/orders/{id}":{
        "parameters":[{"name":"id","in":"path","required":true,"description":"any id"}],
        "get":{"operationId":"show","summary":"Show an order",
          "parameters":[{"name":"id","in":"path","required":true,"description":"which order to show"}]}}}}"##;
    let b = jevbrev::parse(&jevbrev::import_openapi(doc, "s.json").unwrap()).unwrap();
    assert_eq!(b.actions[0].inputs[0].words.as_deref(), Some("any id"));
}

/// S4: a body property with the same name as a path parameter is written as a second input,
/// so the draft fails `check` with "declared twice".
#[test]
fn s4_body_property_shadowing_a_path_param_is_written_twice() {
    let doc = r##"{"openapi":"3.0.0","info":{"title":"S"},"servers":[{"url":"https://s.example"}],
      "paths":{"/items/{id}":{"put":{"operationId":"save","summary":"Save an item",
        "parameters":[{"name":"id","in":"path","required":true,"description":"which item"}],
        "requestBody":{"content":{"application/json":{"schema":{"type":"object","required":["id"],
          "properties":{"id":{"type":"string","description":"the item's id"}}}}}}}}}}"##;
    let b = jevbrev::parse(&jevbrev::import_openapi(doc, "s.json").unwrap()).unwrap();
    assert_eq!(b.actions[0].inputs.len(), 2);
    assert!(jevbrev::check(&b).iter().any(|d| d.message.contains("declared twice")));
}

/// S5: an empty `info.title` writes `api   URL`, which does not parse, so the whole draft is refused.
#[test]
fn s5_empty_title_makes_the_draft_unparseable() {
    let doc = r##"{"openapi":"3.0.0","info":{"title":""},"servers":[{"url":"https://s.example"}],
      "paths":{"/items":{"get":{"operationId":"list","summary":"List items"}}}}"##;
    let draft = jevbrev::import_openapi(doc, "s.json").unwrap();
    assert!(jevbrev::parse(&draft).is_err());
}

/// S6: `ask_for` skips `unasked`, so a read that is not complete only because an answer is
/// missing gets `None`, the same answer as a complete read.
#[test]
fn s6_ask_for_is_none_while_incomplete_from_unasked() {
    let b = jevbrev::load(ONE).unwrap();
    let call2 = jevbrev::frames(&b, "find", "show item 7", None, None).unwrap();
    let r = jevbrev::read(&b, "find", &call2, &json!({})).unwrap();
    assert!(!r.complete);
    assert_eq!(r.inputs["id"]["state"], "unasked");
    assert!(jevbrev::ask_for(&b, &r).is_none());
}

/// S7: Jev says the request does NOT say it, but the pick answer is missing: the input reads
/// `unasked` rather than `unsaid`, though the Noul alone decided it.
#[test]
fn s7_unsaid_noul_with_missing_pick_reads_unasked() {
    let b = jevbrev::load(HOURS).unwrap();
    let call2 = jevbrev::frames(&b, "hours", "open at 9", None, None).unwrap();
    assert!(call2["questions"]["pick.existing"].is_object());
    let answers = json!({ "said.existing": { "noul": 0.05 } });
    let r = jevbrev::read(&b, "hours", &call2, &answers).unwrap();
    assert_eq!(r.inputs["existing"]["state"], "unasked");
}

/// S8: one non-numeric probability discards the whole Choice answer, so a clear pick reads `unasked`.
#[test]
fn s8_one_bad_probability_discards_the_answer() {
    let b = jevbrev::load(HOURS).unwrap();
    let call2 = jevbrev::frames(&b, "hours", "keep them", None, None).unwrap();
    let answers = json!({
        "said.existing": { "noul": 0.95 },
        "pick.existing": { "probabilities": { "keep": 0.97, "reschedule": "n/a" } },
    });
    let r = jevbrev::read(&b, "hours", &call2, &answers).unwrap();
    assert_eq!(r.inputs["existing"]["state"], "unasked");
}

/// S9: a `known` list for a `one:` input replaces the fixed options, so Jev is offered, and
/// can pick, a value the file never allowed.
#[test]
fn s9_known_list_replaces_one_of_options() {
    let b = jevbrev::load(HOURS).unwrap();
    let known = obj(json!({ "existing": ["delete_all", "keep"] }));
    let call2 = jevbrev::frames(&b, "hours", "keep them", Some(&known), None).unwrap();
    let crit = &call2["questions"]["pick.existing"]["criteria"];
    assert!(crit.get("delete_all").is_some());
    assert!(crit.get("reschedule").is_none());
}

/// S10: two actions with the same summary pass `check`, so call 1 offers Jev two identical options.
#[test]
fn s10_duplicate_summaries_pass_check() {
    let t = "api X  https://x.example\n\nread a  GET /a\n  Show the order\n\nread b  GET /b\n  Show the order\n";
    let b = jevbrev::load(t).unwrap();
    let m = jevbrev::menu(&b, "show my order", None);
    assert_eq!(m["questions"]["action"]["criteria"]["a"], m["questions"]["action"]["criteria"]["b"]);
}

/// S11: the date spotter misses plural weekdays that the weekday spotter finds.
#[test]
fn s11_date_spotter_misses_plural_weekdays() {
    assert_eq!(texts(jevbrev::Type::Weekday, "on Mondays"), ["Monday"]);
    assert!(texts(jevbrev::Type::Date, "on Mondays").is_empty());
}

/// S12: the time spotter offers part of a longer number ("1" from "1,200"), though its comment
/// promises "never part of a longer number".
#[test]
fn s12_time_spotter_cuts_a_thousands_number() {
    assert_eq!(texts(jevbrev::Type::Time, "set it to 1,200"), ["1"]);
}

/// S13: weekday abbreviations are not spotted, so "from Mon to Tue" offers no candidates.
#[test]
fn s13_weekday_abbreviations_are_not_spotted() {
    assert!(texts(jevbrev::Type::Weekday, "move her from Mon to Tue").is_empty());
}

/// S14: `normalise` does not merge spellings of one time, so two candidates for the same time
/// read as a conflict (`unsure`).
#[test]
fn s14_normalise_splits_one_time_into_two_values() {
    use jevbrev::spot::normalise;
    assert_ne!(normalise("3pm"), normalise("3 pm"));
    assert_ne!(normalise("3pm"), normalise("3:00pm"));
}
