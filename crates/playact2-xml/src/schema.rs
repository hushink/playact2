//! Upstream-parity XML verification and schema generators (VerifyXML, XSD, Schematron).

use std::collections::HashSet;

use playact2::{
    Factory, LoaderError, NodeKind, NodeManifestInfo, NodeModel, NodeModelKind, PortModel,
    PortModelDirection, is_condition_attribute, validate_allowed_port_name, validate_instance_name,
    validate_model_name, validate_port_name,
};

const MAX_VERIFY_DEPTH: usize = 256;
const MAX_XML_NODES: u32 = 1_000_000;

/// Validates a BT.CPP v4 XML text against the node types registered in `factory`: root/tree
/// structure, node recognition and kind-specific child counts, explicit node syntax (`<Action
/// ID="...">`), ReactiveSequence async-child limits, port attribute existence, model sections and
/// upstream name rules. Errors include the 1-based source line (`Error at line N: ...`).
pub fn verify_xml(xml: &str, factory: &Factory) -> Result<(), LoaderError> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: MAX_XML_NODES,
            entity_resolver: None,
        },
    )
    .map_err(|err| LoaderError::new(format!("XML parse error: {err}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "root" {
        return Err(error_at(
            xml,
            &root,
            "the XML must have a root element named <root>",
        ));
    }
    match root.attribute("PLAYACT_format") {
        Some("1") => {}
        Some(other) => {
            return Err(error_at(
                xml,
                &root,
                format!("unsupported PLAYACT_format=\"{other}\"; expected PLAYACT_format=\"1\""),
            ));
        }
        None => {
            return Err(error_at(
                xml,
                &root,
                "missing PLAYACT_format attribute; expected PLAYACT_format=\"1\"",
            ));
        }
    }
    let mut behavior_tree_count = 0usize;
    let mut models_root: Option<roxmltree::Node<'_, '_>> = None;
    for child in root.children().filter(|node| node.is_element()) {
        match child.tag_name().name() {
            "BehaviorTree" => behavior_tree_count += 1,
            "TreeNodesModel" => {
                if models_root.is_some() {
                    return Err(error_at(
                        xml,
                        &child,
                        "only a single node <TreeNodesModel> is supported",
                    ));
                }
                models_root = Some(child);
            }
            "include" => {}
            other => {
                return Err(error_at(
                    xml,
                    &child,
                    format!("unknown element <{other}> inside <root>"),
                ));
            }
        }
    }
    if let Some(models_root) = &models_root {
        verify_tree_nodes_model(xml, models_root)?;
    }
    for child in root.children().filter(|node| node.is_element()) {
        if child.tag_name().name() == "BehaviorTree" {
            verify_behavior_tree(xml, &child, behavior_tree_count, factory)?;
        }
    }
    Ok(())
}

fn line_of(xml: &str, node: &roxmltree::Node<'_, '_>) -> usize {
    let start = node.range().start.min(xml.len());
    xml[..start].bytes().filter(|byte| *byte == b'\n').count() + 1
}

fn error_at(xml: &str, node: &roxmltree::Node<'_, '_>, message: impl AsRef<str>) -> LoaderError {
    LoaderError::new(format!(
        "Error at line {}: {}",
        line_of(xml, node),
        message.as_ref()
    ))
}

fn verify_tree_nodes_model(
    xml: &str,
    models_root: &roxmltree::Node<'_, '_>,
) -> Result<(), LoaderError> {
    for model in models_root.children().filter(|node| node.is_element()) {
        let tag = model.tag_name().name();
        if !matches!(
            tag,
            "Action" | "Condition" | "Control" | "Decorator" | "SubTree"
        ) {
            return Err(error_at(
                xml,
                &model,
                format!("unknown element <{tag}> in <TreeNodesModel>"),
            ));
        }
        let id = model
            .attribute("ID")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                error_at(
                    xml,
                    &model,
                    format!("<{tag}> in <TreeNodesModel> requires a non-empty ID attribute"),
                )
            })?;
        validate_model_name(id)
            .map_err(|message| error_at(xml, &model, format!("node model '{id}': {message}")))?;
        for child in model.children().filter(|node| node.is_element()) {
            let child_tag = child.tag_name().name();
            match child_tag {
                "input_port" | "output_port" | "inout_port" => {
                    let name = child
                        .attribute("name")
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| {
                            error_at(
                                xml,
                                &child,
                                format!(
                                    "<{child_tag}> in node model '{id}' requires a non-empty 'name' attribute"
                                ),
                            )
                        })?;
                    validate_port_name(name).map_err(|message| {
                        error_at(
                            xml,
                            &child,
                            format!("port '{name}' in node model '{id}': {message}"),
                        )
                    })?;
                }
                "description" | "MetadataFields" => {}
                other => {
                    return Err(error_at(
                        xml,
                        &child,
                        format!("unknown element <{other}> in node model '{id}'"),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn verify_behavior_tree(
    xml: &str,
    element: &roxmltree::Node<'_, '_>,
    behavior_tree_count: usize,
    factory: &Factory,
) -> Result<(), LoaderError> {
    let id = element.attribute("ID").filter(|id| !id.is_empty());
    if id.is_none() && behavior_tree_count > 1 {
        return Err(error_at(
            xml,
            element,
            "the tag <BehaviorTree> must have the attribute [ID]",
        ));
    }
    if let Some(id) = id {
        validate_model_name(id)
            .map_err(|message| error_at(xml, element, format!("BehaviorTree '{id}': {message}")))?;
        if factory.contains(id) {
            return Err(error_at(
                xml,
                element,
                format!(
                    "the ID '{id}' of <BehaviorTree> must not use the name of a registered node"
                ),
            ));
        }
    }
    let mut children = element.children().filter(|node| node.is_element());
    let Some(root_child) = children.next() else {
        return Err(error_at(
            xml,
            element,
            "the tag <BehaviorTree> must have exactly 1 child",
        ));
    };
    if children.next().is_some() {
        return Err(error_at(
            xml,
            element,
            "the tag <BehaviorTree> must have exactly 1 child",
        ));
    }
    verify_element(xml, &root_child, 1, factory)
}

fn verify_element(
    xml: &str,
    node: &roxmltree::Node<'_, '_>,
    depth: usize,
    factory: &Factory,
) -> Result<(), LoaderError> {
    if depth > MAX_VERIFY_DEPTH {
        return Err(error_at(
            xml,
            node,
            format!("maximum XML nesting depth exceeded (limit: {MAX_VERIFY_DEPTH})"),
        ));
    }
    let tag = node.tag_name().name();
    if tag == "SubTree" {
        return verify_subtree(xml, node, factory);
    }
    let explicit = is_explicit_tag(tag);
    let lookup = lookup_name(xml, node, tag, explicit)?;
    validate_model_name(&lookup)
        .map_err(|message| error_at(xml, node, format!("node at <{tag}>: {message}")))?;
    let manifest = factory
        .manifest(&lookup)
        .ok_or_else(|| error_at(xml, node, format!("Node not recognized: {lookup}")))?;
    verify_children_policy(xml, node, &lookup, manifest.kind, factory)?;
    verify_node_attributes(xml, node, tag, explicit, manifest)?;
    for child in node.children().filter(|child| child.is_element()) {
        verify_element(xml, &child, depth + 1, factory)?;
    }
    Ok(())
}

fn is_explicit_tag(tag: &str) -> bool {
    matches!(tag, "Action" | "Condition" | "Control" | "Decorator")
}

fn lookup_name(
    xml: &str,
    node: &roxmltree::Node<'_, '_>,
    tag: &str,
    explicit: bool,
) -> Result<String, LoaderError> {
    if explicit {
        node.attribute("ID")
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                error_at(
                    xml,
                    node,
                    format!("the tag <{tag}> must have the attribute [ID]"),
                )
            })
    } else {
        Ok(tag.to_string())
    }
}

fn verify_subtree(
    xml: &str,
    node: &roxmltree::Node<'_, '_>,
    factory: &Factory,
) -> Result<(), LoaderError> {
    let id = node
        .attribute("ID")
        .filter(|id| !id.is_empty())
        .ok_or_else(|| error_at(xml, node, "the tag <SubTree> must have the attribute [ID]"))?;
    if node.children().any(|child| child.is_element()) {
        return Err(error_at(
            xml,
            node,
            format!("<SubTree> with ID '{id}' should not have any child"),
        ));
    }
    validate_model_name(id)
        .map_err(|message| error_at(xml, node, format!("<SubTree> ID '{id}': {message}")))?;
    if factory.contains(id) {
        return Err(error_at(
            xml,
            node,
            format!("the ID '{id}' of <SubTree> must not use the name of a registered node"),
        ));
    }
    for attr in node.attributes() {
        if attr.namespace().is_some() {
            continue;
        }
        let name = attr.name();
        match name {
            "ID" | "_autoremap" | "_description" | "_fullpath" | "_uid" => {}
            "name" => validate_instance_name(attr.value())
                .map_err(|message| error_at(xml, node, format!("<SubTree>: {message}")))?,
            _ if is_condition_attribute(name) => {}
            _ if name.starts_with('_') => {
                return Err(error_at(
                    xml,
                    node,
                    format!("unknown reserved attribute '{name}' on <SubTree>"),
                ));
            }
            _ => validate_allowed_port_name(name)
                .map_err(|message| error_at(xml, node, format!("<SubTree>: {message}")))?,
        }
    }
    Ok(())
}

fn verify_children_policy(
    xml: &str,
    node: &roxmltree::Node<'_, '_>,
    lookup: &str,
    kind: NodeKind,
    factory: &Factory,
) -> Result<(), LoaderError> {
    let child_count = node.children().filter(|child| child.is_element()).count();
    match kind {
        NodeKind::Action | NodeKind::Condition => {
            if child_count != 0 {
                return Err(error_at(
                    xml,
                    node,
                    format!("the node '{lookup}' must not have any child"),
                ));
            }
        }
        NodeKind::Decorator => {
            if child_count != 1 {
                return Err(error_at(
                    xml,
                    node,
                    format!("the node '{lookup}' must have exactly 1 child"),
                ));
            }
        }
        NodeKind::Control => {
            if child_count == 0 {
                return Err(error_at(
                    xml,
                    node,
                    format!("the node '{lookup}' must have 1 or more children"),
                ));
            }
            if lookup == "TryCatch" && child_count < 2 {
                return Err(error_at(
                    xml,
                    node,
                    "the node 'TryCatch' must have at least 2 children",
                ));
            }
            if lookup == "Finally" && child_count != 2 {
                return Err(error_at(
                    xml,
                    node,
                    "the node 'Finally' must have exactly 2 children",
                ));
            }
            if lookup == "ReactiveSequence" {
                verify_reactive_sequence_children(xml, node, factory)?;
            }
        }
    }
    Ok(())
}

fn verify_reactive_sequence_children(
    xml: &str,
    node: &roxmltree::Node<'_, '_>,
    factory: &Factory,
) -> Result<(), LoaderError> {
    let mut async_count = 0usize;
    for child in node.children().filter(|child| child.is_element()) {
        let child_tag = child.tag_name().name();
        if child_tag == "SubTree" {
            continue;
        }
        let explicit = is_explicit_tag(child_tag);
        let child_name = lookup_name(xml, &child, child_tag, explicit)?;
        let child_manifest = factory
            .manifest(&child_name)
            .ok_or_else(|| error_at(xml, &child, format!("Unknown node type: {child_name}")))?;
        if child_manifest.kind == NodeKind::Control
            && matches!(child_name.as_str(), "AsyncSequence" | "AsyncFallback")
        {
            async_count += 1;
            if async_count > 1 {
                return Err(error_at(
                    xml,
                    node,
                    "A ReactiveSequence cannot have more than one async child.",
                ));
            }
        }
    }
    Ok(())
}

fn verify_node_attributes(
    xml: &str,
    node: &roxmltree::Node<'_, '_>,
    tag: &str,
    explicit: bool,
    manifest: NodeManifestInfo,
) -> Result<(), LoaderError> {
    for attr in node.attributes() {
        if attr.namespace().is_some() {
            continue;
        }
        let name = attr.name();
        match name {
            "ID" if explicit => {}
            "name" => validate_instance_name(attr.value())
                .map_err(|message| error_at(xml, node, format!("<{tag}>: {message}")))?,
            "_description" | "_fullpath" | "_uid" => {}
            _ if is_condition_attribute(name) => {}
            _ if name.starts_with('_') => {
                return Err(error_at(
                    xml,
                    node,
                    format!("unknown reserved attribute '{name}' on <{tag}>"),
                ));
            }
            _ => {
                validate_allowed_port_name(name)
                    .map_err(|message| error_at(xml, node, format!("<{tag}>: {message}")))?;
                if manifest.port(name).is_none() {
                    return Err(error_at(
                        xml,
                        node,
                        format!(
                            "a port with name [{name}] is found in the XML (<{tag}>) but not in the manifest of node '{}'",
                            manifest.name
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Generates an XSD schema for compact XML trees built from `factory`'s registered nodes.
///
/// With `generic = true` only built-in nodes get type definitions and top-level element
/// declarations, and `oneNodeGroup` accepts any element with lax validation (matching upstream).
pub fn write_tree_xsd(factory: &Factory, generic: bool) -> Result<String, LoaderError> {
    let builtin_set: HashSet<String> = factory
        .builtin_names()
        .into_iter()
        .map(str::to_string)
        .collect();
    let models: Vec<NodeModel> = factory
        .node_models()
        .into_iter()
        .filter(|model| !generic || builtin_set.contains(&model.id))
        .collect();

    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(
        "<xs:schema xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" elementFormDefault=\"qualified\">\n",
    );
    out.push_str(COMMON_XSD);
    out.push_str(ROOT_XSD);
    out.push_str("  <xs:group name=\"oneNodeGroup\">\n    <xs:choice>\n");
    if generic {
        out.push_str("      <xs:any namespace=\"##any\" processContents=\"lax\"/>\n");
    } else {
        for model in &models {
            let id = xml_escape(&model.id);
            out.push_str(&format!(
                "      <xs:element name=\"{id}\" type=\"{id}Type\"/>\n"
            ));
        }
    }
    out.push_str("    </xs:choice>\n  </xs:group>\n");
    out.push_str(INCLUDE_XSD);
    out.push_str(BEHAVIOR_TREE_XSD);
    out.push_str(TREE_NODES_MODEL_XSD);
    for model in &models {
        let id = xml_escape(&model.id);
        out.push_str(&format!("  <xs:complexType name=\"{id}Type\">\n"));
        match model.kind {
            NodeModelKind::Decorator if model.id != "SubTree" => {
                out.push_str(
                    "    <xs:group ref=\"oneNodeGroup\" minOccurs=\"1\" maxOccurs=\"1\"/>\n",
                );
            }
            NodeModelKind::Control => {
                out.push_str(
                    "    <xs:group ref=\"oneNodeGroup\" minOccurs=\"0\" maxOccurs=\"unbounded\"/>\n",
                );
            }
            _ => {}
        }
        out.push_str("    <xs:attributeGroup ref=\"commonAttributeGroup\"/>\n");
        if model.id == "SubTree" {
            out.push_str(
                "    <xs:attribute name=\"_autoremap\" type=\"booleanOrBlackboardType\" default=\"false\"/>\n",
            );
            out.push_str("    <xs:attribute name=\"ID\" type=\"xs:string\" use=\"required\"/>\n");
            out.push_str("    <xs:anyAttribute processContents=\"skip\"/>\n");
        } else {
            for port in &model.ports {
                let name = xml_escape(&port.name);
                out.push_str(&format!("    <xs:attribute name=\"{name}\""));
                let ty = xsd_port_type(port);
                if !ty.is_empty() {
                    out.push_str(&format!(" type=\"{ty}\""));
                }
                match &port.default_value {
                    Some(default) => out.push_str(&format!(" default=\"{}\"", xml_escape(default))),
                    None => out.push_str(" use=\"required\""),
                }
                out.push_str("/>\n");
            }
        }
        out.push_str("  </xs:complexType>\n");
    }
    if generic {
        for model in &models {
            let id = xml_escape(&model.id);
            out.push_str(&format!(
                "  <xs:element name=\"{id}\" type=\"{id}Type\"/>\n"
            ));
        }
    }
    out.push_str("</xs:schema>\n");
    Ok(out)
}

fn xsd_port_type(port: &PortModel) -> &'static str {
    if port.direction == PortModelDirection::Output {
        return "blackboardType";
    }
    let type_name = port.type_name.as_deref().unwrap_or("");
    let short = type_name.rsplit("::").next().unwrap_or(type_name);
    match short {
        "bool" => "booleanOrBlackboardType",
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" => "integerOrBlackboardType",
        "f32" | "f64" => "decimalOrBlackboardType",
        "String" => "stringOrBlackboardType",
        _ => "",
    }
}

/// Generates an ISO Schematron schema with cross-reference rules for BT.CPP v4 XML
/// (TreeNodesModel completeness, explicit-notation structure, SubTree resolution, main tree).
pub fn write_tree_schematron(factory: &Factory) -> String {
    let builtin_pipe = format!("|{}|", factory.builtin_names().join("|"));
    SCHEMATRON_TEMPLATE.replace("##BUILTIN_PIPE##", &builtin_pipe)
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

const COMMON_XSD: &str = r#"  <xs:simpleType name="blackboardType">
    <xs:restriction base="xs:string">
      <xs:pattern value="\{.*\}"/>
    </xs:restriction>
  </xs:simpleType>
  <xs:simpleType name="booleanOrBlackboardType">
    <xs:union memberTypes="xs:boolean blackboardType"/>
  </xs:simpleType>
  <xs:simpleType name="integerOrBlackboardType">
    <xs:union memberTypes="xs:integer blackboardType"/>
  </xs:simpleType>
  <xs:simpleType name="decimalOrBlackboardType">
    <xs:union memberTypes="xs:decimal blackboardType"/>
  </xs:simpleType>
  <xs:simpleType name="stringOrBlackboardType">
    <xs:union memberTypes="xs:string blackboardType"/>
  </xs:simpleType>
  <xs:simpleType name="descriptionType">
    <xs:restriction base="xs:string">
      <xs:whiteSpace value="preserve"/>
    </xs:restriction>
  </xs:simpleType>
  <xs:complexType name="inputPortType">
    <xs:simpleContent>
      <xs:extension base="xs:string">
        <xs:attribute name="name" type="xs:string" use="required"/>
        <xs:attribute name="type" type="xs:string" use="optional"/>
        <xs:attribute name="default" type="xs:string" use="optional"/>
        <xs:attribute name="description" type="xs:string" use="optional"/>
      </xs:extension>
    </xs:simpleContent>
  </xs:complexType>
  <xs:complexType name="outputPortType">
    <xs:simpleContent>
      <xs:extension base="xs:string">
        <xs:attribute name="name" type="xs:string" use="required"/>
        <xs:attribute name="type" type="xs:string" use="optional"/>
        <xs:attribute name="description" type="xs:string" use="optional"/>
      </xs:extension>
    </xs:simpleContent>
  </xs:complexType>
  <xs:complexType name="inoutPortType">
    <xs:simpleContent>
      <xs:extension base="xs:string">
        <xs:attribute name="name" type="xs:string" use="required"/>
        <xs:attribute name="type" type="xs:string" use="optional"/>
        <xs:attribute name="default" type="xs:string" use="optional"/>
        <xs:attribute name="description" type="xs:string" use="optional"/>
      </xs:extension>
    </xs:simpleContent>
  </xs:complexType>
  <xs:attributeGroup name="preconditionAttributeGroup">
    <xs:attribute name="_failureIf" type="xs:string" use="optional"/>
    <xs:attribute name="_onlyIf" type="xs:string" use="optional"/>
    <xs:attribute name="_onStart" type="xs:string" use="optional"/>
    <xs:attribute name="_skipIf" type="xs:string" use="optional"/>
    <xs:attribute name="_successIf" type="xs:string" use="optional"/>
    <xs:attribute name="_while" type="xs:string" use="optional"/>
  </xs:attributeGroup>
  <xs:attributeGroup name="postconditionAttributeGroup">
    <xs:attribute name="_onSuccess" type="xs:string" use="optional"/>
    <xs:attribute name="_onFailure" type="xs:string" use="optional"/>
    <xs:attribute name="_post" type="xs:string" use="optional"/>
    <xs:attribute name="_onHalted" type="xs:string" use="optional"/>
  </xs:attributeGroup>
  <xs:attributeGroup name="commonAttributeGroup">
    <xs:attribute name="name" type="xs:string" use="optional"/>
    <xs:attributeGroup ref="preconditionAttributeGroup"/>
    <xs:attributeGroup ref="postconditionAttributeGroup"/>
  </xs:attributeGroup>
  <xs:complexType name="treeNodesModelNodeType">
    <xs:sequence>
      <xs:choice minOccurs="0" maxOccurs="unbounded">
        <xs:element name="input_port" type="inputPortType"/>
        <xs:element name="output_port" type="outputPortType"/>
        <xs:element name="inout_port" type="inoutPortType"/>
      </xs:choice>
      <xs:element name="description" type="descriptionType" minOccurs="0" maxOccurs="1"/>
      <xs:element name="MetadataFields" type="metadataFieldsType" minOccurs="0" maxOccurs="1"/>
    </xs:sequence>
    <xs:attribute name="ID" type="xs:string" use="required"/>
    <xs:attribute name="description" type="xs:string" use="optional"/>
  </xs:complexType>
  <xs:complexType name="metadataFieldsType">
    <xs:sequence>
      <xs:element name="Metadata" type="metadataType" minOccurs="0" maxOccurs="unbounded"/>
    </xs:sequence>
  </xs:complexType>
  <xs:complexType name="metadataType">
    <xs:anyAttribute processContents="skip"/>
  </xs:complexType>
  <xs:group name="treeNodesModelNodeGroup">
    <xs:choice>
      <xs:element name="Action" type="treeNodesModelNodeType"/>
      <xs:element name="Condition" type="treeNodesModelNodeType"/>
      <xs:element name="Control" type="treeNodesModelNodeType"/>
      <xs:element name="Decorator" type="treeNodesModelNodeType"/>
      <xs:element name="SubTree" type="treeNodesModelNodeType"/>
    </xs:choice>
  </xs:group>
"#;

const ROOT_XSD: &str = r#"  <xs:element name="root">
    <xs:complexType>
      <xs:sequence>
        <xs:choice minOccurs="0" maxOccurs="unbounded">
          <xs:element ref="include"/>
          <xs:element ref="BehaviorTree"/>
        </xs:choice>
        <xs:element ref="TreeNodesModel" minOccurs="0" maxOccurs="1"/>
      </xs:sequence>
      <xs:attribute name="PLAYACT_format" type="xs:string" use="required"/>
      <xs:attribute name="main_tree_to_execute" type="xs:string" use="optional"/>
      <xs:attribute name="PLAYACT_version" type="xs:string" use="optional"/>
    </xs:complexType>
  </xs:element>
"#;

const INCLUDE_XSD: &str = r#"  <xs:element name="include">
    <xs:complexType>
      <xs:attribute name="path" type="xs:string" use="required"/>
      <xs:attribute name="ros_pkg" type="xs:string" use="optional"/>
    </xs:complexType>
  </xs:element>
"#;

const BEHAVIOR_TREE_XSD: &str = r#"  <xs:element name="BehaviorTree">
    <xs:complexType>
      <xs:group ref="oneNodeGroup"/>
      <xs:attribute name="ID" type="xs:string" use="required"/>
    </xs:complexType>
  </xs:element>
"#;

const TREE_NODES_MODEL_XSD: &str = r#"  <xs:element name="TreeNodesModel">
    <xs:complexType>
      <xs:group ref="treeNodesModelNodeGroup" minOccurs="0" maxOccurs="unbounded"/>
    </xs:complexType>
  </xs:element>
"#;

const SCHEMATRON_TEMPLATE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sch:schema xmlns:sch="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt">
  <sch:title>playact2 BehaviorTree XML validation rules</sch:title>
  <sch:pattern id="treeNodesModel">
    <sch:title>TreeNodesModel completeness</sch:title>
    <sch:rule context="/root/BehaviorTree//*[
        not(contains('##BUILTIN_PIPE##', concat('|', local-name(), '|'))) and
        local-name() != 'Action' and local-name() != 'Condition' and
        local-name() != 'Control' and local-name() != 'Decorator' and
        local-name() != 'SubTree'
      ]">
      <sch:assert test="/root/TreeNodesModel/*[@ID = local-name(current())]">
        Custom node '&#x3C;sch:value-of select="local-name()"/&#x3E;' used in tree
        '&#x3C;sch:value-of select="ancestor::BehaviorTree/@ID"/&#x3E;' has no TreeNodesModel entry.
      </sch:assert>
    </sch:rule>
  </sch:pattern>
  <sch:pattern id="explicitNodeStructure">
    <sch:title>Explicit-notation node structure</sch:title>
    <sch:rule context="/root/BehaviorTree//*[@ID and (local-name() = 'Action' or local-name() = 'Condition')]">
      <sch:assert test="count(*) = 0">
        Action/Condition nodes must have no children (has <sch:value-of select="count(*)"/>).
      </sch:assert>
    </sch:rule>
    <sch:rule context="/root/BehaviorTree//*[@ID and local-name() = 'Decorator']">
      <sch:assert test="count(*) = 1">
        Decorator nodes must have exactly one child (has <sch:value-of select="count(*)"/>).
      </sch:assert>
    </sch:rule>
    <sch:rule context="/root/BehaviorTree//*[@ID and local-name() = 'Control']">
      <sch:assert test="count(*) >= 1">
        Control nodes must have at least one child.
      </sch:assert>
    </sch:rule>
  </sch:pattern>
  <sch:pattern id="subtreeResolution">
    <sch:title>SubTree ID cross-references</sch:title>
    <sch:rule context="/root/BehaviorTree//SubTree[@ID]">
      <sch:assert test="/root/BehaviorTree[@ID = current()/@ID] or /root/include">
        SubTree ID is not defined in this file (or no include is present).
      </sch:assert>
    </sch:rule>
  </sch:pattern>
  <sch:pattern id="rootStructure">
    <sch:title>Root element consistency</sch:title>
    <sch:rule context="/root[@main_tree_to_execute]">
      <sch:assert test="BehaviorTree[@ID = current()/@main_tree_to_execute]">
        main_tree_to_execute does not match any BehaviorTree ID in this file.
      </sch:assert>
    </sch:rule>
  </sch:pattern>
</sch:schema>
"#;
