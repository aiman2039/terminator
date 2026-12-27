use super::*;
use ::highlight::Language;

#[test]
fn outline_lists_nested_declarations_in_order() {
    let text = "mod m {\n    pub struct S;\n    impl Clone for S {\n        fn clone(&self) -> S { S }\n    }\n}\nfn main() {}\n";
    let symbols = outline(Language::Rust, text).expect("outline");
    let shape: Vec<(&str, usize, u32)> = symbols
        .iter()
        .map(|symbol| {
            (
                symbol.name.as_str(),
                symbol.depth,
                symbol.selection.start.line,
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            ("m", 0, 0),
            ("S", 1, 1),
            ("impl Clone for S", 1, 2),
            ("clone", 2, 3),
            ("main", 0, 6),
        ]
    );
    let python = outline(
        Language::Python,
        "class A:\n    def f(self):\n        pass\n",
    )
    .unwrap();
    assert_eq!(
        python
            .iter()
            .map(|s| (s.name.as_str(), s.depth))
            .collect::<Vec<_>>(),
        [("A", 0), ("f", 1)]
    );
    assert!(outline(Language::Json, "{}").is_none());
}
