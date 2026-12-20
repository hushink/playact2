use playact2::*;

#[derive(Debug, Clone, PartialEq)]
struct Point {
    x: i32,
    y: i32,
}

impl PortValue for Point {
    fn from_port_str(text: &str) -> Result<Self, String> {
        let (x, y) = text.split_once(',').ok_or("expected x,y")?;
        Ok(Self {
            x: x.trim().parse().map_err(|_| "bad x".to_string())?,
            y: y.trim().parse().map_err(|_| "bad y".to_string())?,
        })
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(format!("{},{}", self.x, self.y))
    }

    fn from_port_json(text: &str) -> Result<Self, String> {
        let inner = text
            .trim()
            .strip_prefix('{')
            .and_then(|text| text.strip_suffix('}'))
            .ok_or("expected JSON object")?;
        let mut x = None;
        let mut y = None;
        for field in inner.split(',') {
            let (name, value) = field.split_once(':').ok_or("bad field")?;
            let value = value.trim().parse::<i32>().map_err(|_| "bad value")?;
            match name.trim().trim_matches('"') {
                "x" => x = Some(value),
                "y" => y = Some(value),
                other => return Err(format!("unknown field '{other}'")),
            }
        }
        Ok(Self {
            x: x.ok_or("missing x")?,
            y: y.ok_or("missing y")?,
        })
    }
}

#[derive(BTNode)]
#[node(name = "MovePoint", kind = "action")]
struct MovePoint {
    #[port(input, default = "json:{\"x\":9,\"y\":10}")]
    point: Input<Point>,
    #[port(input, default = "1,2")]
    plain: Input<Point>,
}

impl Node for MovePoint {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.point.get(ctx)?;
        self.plain.get(ctx)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(BTNode)]
#[node(name = "JsonBuiltinDefaults", kind = "action")]
struct JsonBuiltinDefaults {
    #[port(input, default = "json:42")]
    count: Input<u32>,
    #[port(input, default = "json:true")]
    flag: Input<bool>,
}

impl Node for JsonBuiltinDefaults {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        assert_eq!(self.count.get(ctx)?, 42);
        assert!(self.flag.get(ctx)?);
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn derived_builtin_json_defaults_use_port_text_conversion() {
    let node = JsonBuiltinDefaults::from_port_values(&[]).unwrap();
    assert_eq!(node.count.default_value(), Some(&42));
    assert_eq!(node.flag.default_value(), Some(&true));
}

#[test]
fn parse_port_text_routes_json_prefix_to_from_port_json() {
    assert_eq!(
        parse_port_text::<Point>(r#"json:{"x":9,"y":10}"#).unwrap(),
        Point { x: 9, y: 10 }
    );
    assert_eq!(
        parse_port_text::<Point>("3,4").unwrap(),
        Point { x: 3, y: 4 }
    );
    assert_eq!(parse_port_text::<u32>("json:42").unwrap(), 42);
    assert_eq!(parse_port_text::<f64>("json:2.5").unwrap(), 2.5);
    assert!(parse_port_text::<u32>("json:not-a-number").is_err());
}

#[test]
fn derived_node_parses_json_defaults_and_port_literals() {
    let mut tree = TreeBuilder::new()
        .build(node(MovePoint {
            point: Input::new(Key::new("point"))
                .with_parser(parse_port_text::<Point>)
                .with_default_result(parse_port_text::<Point>(r#"json:{"x":9,"y":10}"#)),
            plain: Input::new(Key::new("plain"))
                .with_parser(parse_port_text::<Point>)
                .with_default_result(parse_port_text::<Point>("1,2")),
        }))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut factory = Factory::new();
    factory.register_ports::<MovePoint>().unwrap();
    let built = factory
        .build_with_ports(
            "MovePoint",
            &[
                PortValueDef {
                    port: "point".into(),
                    value: r#"json:{"x":1,"y":2}"#.into(),
                },
                PortValueDef {
                    port: "plain".into(),
                    value: "5,6".into(),
                },
            ],
        )
        .unwrap();
    let mut tree = TreeBuilder::new()
        .build(NodeBuilder::from_boxed(built, "move".into()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn input_converts_json_string_blackboard_entries() {
    #[derive(BTNode)]
    #[node(name = "ReadPoint", kind = "action")]
    struct ReadPoint {
        #[port(input, convertible)]
        #[allow(dead_code)]
        point: Input<Point>,
    }
    impl Node for ReadPoint {
        fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
            let point = self.point.get(ctx)?;
            assert_eq!(point, Point { x: 7, y: 8 });
            Ok(Status::Success)
        }
        fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
            Ok(())
        }
        fn kind(&self) -> NodeKind {
            NodeKind::Action
        }
    }
    let mut factory = Factory::new();
    factory.register_ports::<ReadPoint>().unwrap();
    let built = factory
        .build_with_ports(
            "ReadPoint",
            &[PortValueDef {
                port: "point".into(),
                value: "{p}".into(),
            }],
        )
        .unwrap();
    let mut tree = TreeBuilder::new()
        .build(NodeBuilder::from_boxed(built, "read".into()))
        .unwrap();
    tree.blackboard_mut()
        .set(
            &Key::<String>::new("p"),
            r#"json:{"x":7,"y":8}"#.to_string(),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
