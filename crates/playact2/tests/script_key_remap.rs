use std::collections::HashMap;

use playact2::*;

fn remap(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn rewrite_script_keys_rewrites_bare_identifiers_only() {
    let map = remap(&[("result", "{out}"), ("flag", "{input_flag}")]);
    assert_eq!(
        rewrite_script_keys("result = flag + 1", &map),
        "out = input_flag + 1"
    );
    assert_eq!(
        rewrite_script_keys(
            "let s = \"result\"; // result\n/* flag */ result += flag",
            &map
        ),
        "let s = \"result\"; // result\n/* flag */ out += input_flag"
    );
    assert_eq!(
        rewrite_script_keys("obj.result + result(x)", &map),
        "obj.result + result(x)"
    );
    assert_eq!(
        rewrite_script_keys("if flag { result } else { result }", &map),
        "if input_flag { out } else { out }"
    );
}

#[test]
fn rewrite_script_keys_skips_identity_literals_and_invalid_targets() {
    let map = remap(&[
        ("same", "{same}"),
        ("self_ref", "="),
        ("lit", "5"),
        ("bad_target", "{not-valid}"),
        ("if", "{cond}"),
    ]);
    assert_eq!(
        rewrite_script_keys("same = self_ref + lit + bad_target; if x { 1 }", &map),
        "same = self_ref + lit + bad_target; if x { 1 }"
    );
    assert_eq!(rewrite_script_keys("result = 1", &remap(&[])), "result = 1");
}
