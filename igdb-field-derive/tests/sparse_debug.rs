use igdb_field_derive::SparseDebug;

/// Stands in for `url::Url`, whose `Debug` output is long.
struct Address(&'static str);

impl Address {
    fn as_str(&self) -> &str {
        self.0
    }
}

#[derive(SparseDebug)]
struct Record {
    id: u32,
    name: Option<String>,
    r#type: Option<u8>,
    tags: Vec<u32>,
    flag: bool,
    #[sparse_debug(as_str)]
    url: Option<Address>,
    #[sparse_debug(as_str)]
    home: Address,
}

fn empty() -> Record {
    Record {
        id: 1,
        name: None,
        r#type: None,
        tags: vec![],
        flag: false,
        url: None,
        home: Address("https://example.com"),
    }
}

#[test]
fn empty_fields_are_left_out() {
    assert_eq!(
        format!("{:?}", empty()),
        r#"Record { id: 1, flag: false, home: "https://example.com" }"#
    );
}

#[test]
fn present_values_are_printed_without_some() {
    let record = Record {
        name: Some("Doom".to_owned()),
        r#type: Some(3),
        tags: vec![5, 12],
        flag: true,
        url: Some(Address("https://example.com/doom")),
        ..empty()
    };
    assert_eq!(
        format!("{record:?}"),
        r#"Record { id: 1, name: "Doom", type: 3, tags: [5, 12], flag: true, url: "https://example.com/doom", home: "https://example.com" }"#
    );
}

#[test]
fn zero_and_empty_text_are_values() {
    let record = Record {
        name: Some(String::new()),
        r#type: Some(0),
        ..empty()
    };
    assert_eq!(
        format!("{record:?}"),
        r#"Record { id: 1, name: "", type: 0, flag: false, home: "https://example.com" }"#
    );
}

#[test]
fn pretty_output_matches_the_std_derive() {
    #[derive(SparseDebug)]
    struct Pair {
        a: u8,
        b: Option<u8>,
        c: Vec<u8>,
    }
    #[derive(Debug)]
    #[allow(dead_code)]
    struct Standard {
        a: u8,
        b: u8,
        c: Vec<u8>,
    }

    let sparse = Pair {
        a: 1,
        b: Some(2),
        c: vec![3],
    };
    let standard = Standard {
        a: 1,
        b: 2,
        c: vec![3],
    };
    assert_eq!(
        format!("{sparse:#?}").replace("Pair", "Standard"),
        format!("{standard:#?}")
    );
}

#[test]
fn generic_structs_are_supported() {
    #[derive(SparseDebug)]
    struct Wrapper<T> {
        value: Option<T>,
    }
    assert_eq!(
        format!("{:?}", Wrapper { value: Some(4) }),
        "Wrapper { value: 4 }"
    );
    assert_eq!(format!("{:?}", Wrapper::<u8> { value: None }), "Wrapper");
}
