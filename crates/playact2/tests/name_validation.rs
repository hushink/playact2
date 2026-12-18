use playact2::*;

#[test]
fn model_name_validation_matches_upstream_rules() {
    for valid in [
        "ValidName",
        "my_action",
        "My-Action",
        "action123",
        "检查门状态",
        "1LeadingDigit",
    ] {
        assert!(
            validate_model_name(valid).is_ok(),
            "{valid} should be valid"
        );
    }
    for invalid in [
        "",
        "Root",
        "root",
        "My Action",
        "request.name",
        "path/to/node",
        "a\\b",
        "a:b",
        "a*b",
        "a?b",
        "a|b",
        "a<b",
        "a>b",
        "a&b",
        "a\"b",
        "a'b",
        "a\tb",
        "a\nb",
        "a\rb",
        "a\x07b",
        "a\x7fb",
    ] {
        assert!(
            validate_model_name(invalid).is_err(),
            "{invalid:?} should be invalid"
        );
    }
}

#[test]
fn port_name_validation_matches_upstream_rules() {
    for valid in [
        "input",
        "output_value",
        "myPort123",
        "Port_With_Underscore",
        "_myPort",
        "检查",
    ] {
        assert!(validate_port_name(valid).is_ok(), "{valid} should be valid");
    }
    for invalid in [
        "",
        "1port",
        "123",
        "port name",
        "port.name",
        "port<T>",
        "ID",
        "name",
        "_description",
        "_skipIf",
        "_successIf",
        "_failureIf",
        "_while",
        "_onlyIf",
        "_onStart",
        "_onSuccess",
        "_onFailure",
        "_onHalted",
        "_post",
        "_autoremap",
        "__shared_blackboard",
    ] {
        assert!(
            validate_port_name(invalid).is_err(),
            "{invalid:?} should be invalid"
        );
    }

    assert!(validate_allowed_port_name("output_value").is_ok());
    assert!(validate_allowed_port_name("检查").is_ok());
    for invalid in [
        "",
        "_private",
        "1port",
        "name",
        "ID",
        "port.name",
        "_failureIf",
    ] {
        assert!(
            validate_allowed_port_name(invalid).is_err(),
            "{invalid:?} should not be an allowed node port name"
        );
    }
}

#[test]
fn instance_name_validation_allows_spaces_dots_and_unicode_but_not_control_chars() {
    for valid in [
        "",
        "my_success_node",
        "my success node",
        "node.name",
        "检查门状态",
        "tab\tallowed",
        "newline\nallowed",
        "cr\rallowed",
    ] {
        assert!(
            validate_instance_name(valid).is_ok(),
            "{valid:?} should be valid"
        );
    }
    for invalid in ["a\0b", "a\x07b", "a\x01b", "a\x7fb"] {
        assert!(
            validate_instance_name(invalid).is_err(),
            "{invalid:?} should be invalid"
        );
    }
}

#[test]
fn factory_registration_validates_manifest_names_and_ports() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    assert!(matches!(
        factory.register_builder(NodeManifestInfo::new("Bad.Name", NodeKind::Action, &[]), || {
            Ok(Box::new(AlwaysSuccess::new()) as Box<dyn Node>)
        }),
        Err(RegistryError::InvalidName { name, .. }) if name == "Bad.Name"
    ));
    assert!(matches!(
        factory.register_builder(NodeManifestInfo::new("Root", NodeKind::Action, &[]), || {
            Ok(Box::new(AlwaysSuccess::new()) as Box<dyn Node>)
        }),
        Err(RegistryError::InvalidName { name, .. }) if name == "Root"
    ));

    const BAD_PORTS: &[PortManifest] = &[PortManifest::new::<u32>("1bad", PortDirection::Input)];
    assert!(matches!(
        factory.register_builder(
            NodeManifestInfo::new("BadPort", NodeKind::Action, BAD_PORTS),
            || { Ok(Box::new(AlwaysSuccess::new()) as Box<dyn Node>) }
        ),
        Err(RegistryError::InvalidName { name, message }) if name == "1bad" && !message.is_empty()
    ));

    const RESERVED_PORTS: &[PortManifest] =
        &[PortManifest::new::<u32>("name", PortDirection::Input)];
    assert!(matches!(
        factory.register_builder(
            NodeManifestInfo::new("ReservedPort", NodeKind::Action, RESERVED_PORTS),
            || { Ok(Box::new(AlwaysSuccess::new()) as Box<dyn Node>) }
        ),
        Err(RegistryError::InvalidName { name, .. }) if name == "name"
    ));

    const UNICODE_PORTS: &[PortManifest] =
        &[PortManifest::new::<u32>("检查", PortDirection::Input)];
    factory
        .register_builder(
            NodeManifestInfo::new("检查门状态", NodeKind::Action, UNICODE_PORTS),
            || Ok(Box::new(AlwaysSuccess::new()) as Box<dyn Node>),
        )
        .unwrap();
    assert!(factory.contains("检查门状态"));
}
