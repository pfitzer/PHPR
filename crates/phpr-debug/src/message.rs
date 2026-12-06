//! The XML messages Xdebug sends: the `init` packet and the responses to commands.

use base64::Engine as _;
use roxmltree::{Document, Node};

use crate::error::DebugError;

/// What Xdebug says when it connects: which script runs and who runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Init {
    /// URI of the entry script, in the server's paths (`file:///app/public/index.php`).
    pub file_uri: String,
    /// The language, `PHP`.
    pub language: String,
    /// The PHP version, when Xdebug names it.
    pub language_version: Option<String>,
    /// Name of the engine, `Xdebug`.
    pub engine: String,
    /// Version of the engine.
    pub engine_version: String,
    /// The process id of the debugged process.
    pub app_id: String,
    /// The IDE key Xdebug was configured with.
    pub ide_key: Option<String>,
}

/// What the HTTP request of a connection says, read from `$_SERVER`. Empty for a script that
/// runs on the command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestInfo {
    /// The name of the server, such as `127.0.0.1` or `shop.test`.
    pub server_name: Option<String>,
    /// The port the request came in on.
    pub server_port: Option<u16>,
    /// The path and query of the request.
    pub request_uri: Option<String>,
}

/// The state of the debugged script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Connected, nothing has run yet.
    Starting,
    /// The script ended; it can still be inspected.
    Stopping,
    /// The session is over.
    Stopped,
    /// The script runs.
    Running,
    /// The script is paused, at a breakpoint or after a step.
    Break,
    /// A state this crate does not know.
    Other(String),
}

impl Status {
    fn parse(text: &str) -> Self {
        match text {
            "starting" => Self::Starting,
            "stopping" => Self::Stopping,
            "stopped" => Self::Stopped,
            "running" => Self::Running,
            "break" => Self::Break,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// A place in a file of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// File URI in the server's paths.
    pub file_uri: String,
    /// Line, counted from 1.
    pub line: u32,
}

/// One frame of the call stack; level 0 is where the script stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// 0 for the innermost frame.
    pub level: u32,
    /// The function, such as `App\Cart->add`, or `{main}`.
    pub function: String,
    /// Where the frame stands.
    pub location: Location,
}

/// A variable and, when it is an array or object, its children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    /// Name as shown, such as `$sku` or `items`.
    pub name: String,
    /// Expression that reads it again, such as `$this->items`.
    pub full_name: String,
    /// PHP type: `int`, `string`, `array`, `object`, ...
    pub kind: String,
    /// The class of an object.
    pub class_name: Option<String>,
    /// The value of a scalar, decoded.
    pub value: Option<String>,
    /// How many children the value has in all.
    pub num_children: u32,
    /// The children Xdebug sent (a page of them).
    pub children: Vec<Property>,
}

/// The answer to one command.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Response {
    /// The command it answers.
    pub command: String,
    /// The id the command carried.
    pub transaction_id: u32,
    /// The state, for commands that run code.
    pub status: Option<Status>,
    /// Why the state changed, for example `ok`.
    pub reason: Option<String>,
    /// Where the script stopped, for a `break`.
    pub location: Option<Location>,
    /// Id of a breakpoint that was set.
    pub breakpoint_id: Option<String>,
    /// The frames of `stack_get`.
    pub frames: Vec<Frame>,
    /// The variables of `context_get`.
    pub properties: Vec<Property>,
    /// Set when Xdebug refused the command: code and message.
    pub error: Option<(u32, String)>,
}

/// A packet from Xdebug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Message {
    Init(Init),
    Response(Response),
    /// `stream` and `notify` packets, which this crate does not use.
    Other,
}

/// Parses the XML of one packet.
pub(crate) fn parse_message(xml: &str) -> Result<Message, DebugError> {
    let document = Document::parse(xml).map_err(|error| DebugError::Message(error.to_string()))?;
    let root = document.root_element();
    match root.tag_name().name() {
        "init" => Ok(Message::Init(parse_init(root))),
        "response" => Ok(Message::Response(parse_response(root)?)),
        _ => Ok(Message::Other),
    }
}

/// An attribute by its local name, whatever its namespace (`xdebug:language_version`).
fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value())
}

/// The text of the first child element with this name.
fn child_text(node: Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
        .map(|child| child.text().unwrap_or_default().to_owned())
}

fn parse_init(root: Node<'_, '_>) -> Init {
    let engine = root
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "engine");
    Init {
        file_uri: attribute(root, "fileuri").unwrap_or_default().to_owned(),
        language: attribute(root, "language").unwrap_or_default().to_owned(),
        language_version: attribute(root, "language_version").map(str::to_owned),
        engine: engine
            .and_then(|engine| engine.text())
            .unwrap_or_default()
            .to_owned(),
        engine_version: engine
            .and_then(|engine| attribute(engine, "version"))
            .unwrap_or_default()
            .to_owned(),
        app_id: attribute(root, "appid").unwrap_or_default().to_owned(),
        ide_key: attribute(root, "idekey").map(str::to_owned),
    }
}

fn parse_response(root: Node<'_, '_>) -> Result<Response, DebugError> {
    let mut response = Response {
        command: attribute(root, "command").unwrap_or_default().to_owned(),
        transaction_id: attribute(root, "transaction_id")
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| DebugError::Message("a response without transaction_id".into()))?,
        status: attribute(root, "status").map(Status::parse),
        reason: attribute(root, "reason").map(str::to_owned),
        breakpoint_id: attribute(root, "id").map(str::to_owned),
        ..Response::default()
    };

    for child in root.children().filter(Node::is_element) {
        match child.tag_name().name() {
            // `<xdebug:message filename=".." lineno=".."/>` names where a `break` happened.
            "message" => {
                if let (Some(file_uri), Some(line)) =
                    (attribute(child, "filename"), attribute(child, "lineno"))
                {
                    response.location = Some(Location {
                        file_uri: file_uri.to_owned(),
                        line: line.parse().unwrap_or(0),
                    });
                }
            }
            "stack" => response.frames.push(parse_frame(child)),
            "property" => response.properties.push(parse_property(child)),
            "error" => {
                let code = attribute(child, "code")
                    .and_then(|code| code.parse().ok())
                    .unwrap_or(0);
                let message = child_text(child, "message").unwrap_or_default();
                response.error = Some((code, message));
            }
            _ => {}
        }
    }
    Ok(response)
}

fn parse_frame(node: Node<'_, '_>) -> Frame {
    Frame {
        level: attribute(node, "level")
            .and_then(|level| level.parse().ok())
            .unwrap_or(0),
        function: attribute(node, "where").unwrap_or_default().to_owned(),
        location: Location {
            file_uri: attribute(node, "filename").unwrap_or_default().to_owned(),
            line: attribute(node, "lineno")
                .and_then(|line| line.parse().ok())
                .unwrap_or(0),
        },
    }
}

fn parse_property(node: Node<'_, '_>) -> Property {
    let kind = attribute(node, "type").unwrap_or_default().to_owned();
    let has_children = attribute(node, "children") == Some("1");
    let value =
        (!has_children && kind != "null" && kind != "uninitialized").then(|| property_value(node));
    Property {
        name: attribute(node, "name").unwrap_or_default().to_owned(),
        full_name: attribute(node, "fullname").unwrap_or_default().to_owned(),
        kind,
        class_name: attribute(node, "classname").map(str::to_owned),
        value,
        num_children: attribute(node, "numchildren")
            .and_then(|count| count.parse().ok())
            .unwrap_or(0),
        children: node
            .children()
            .filter(|child| child.is_element() && child.tag_name().name() == "property")
            .map(parse_property)
            .collect(),
    }
}

/// The value of a scalar; strings arrive base64-encoded.
fn property_value(node: Node<'_, '_>) -> String {
    let text: String = node
        .children()
        .filter(Node::is_text)
        .filter_map(|text| text.text())
        .collect();
    if attribute(node, "encoding") == Some("base64") {
        base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or(text)
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Packets recorded from Xdebug 3.5.3 with PHP 8.5.13 (the spike of ADR 0007).
    const INIT: &str = r#"<?xml version="1.0" encoding="iso-8859-1"?>
<init xmlns="urn:debugger_protocol_v1" xmlns:xdebug="https://xdebug.org/dbgp/xdebug" fileuri="file:///app/public/index.php" language="PHP" xdebug:language_version="8.5.13" protocol_version="1.0" appid="126623030437568" idekey="phpr"><engine version="3.5.3"><![CDATA[Xdebug]]></engine><author><![CDATA[Derick Rethans]]></author></init>"#;

    const BREAK: &str = r#"<?xml version="1.0" encoding="iso-8859-1"?>
<response xmlns="urn:debugger_protocol_v1" xmlns:xdebug="https://xdebug.org/dbgp/xdebug" command="run" transaction_id="2" status="break" reason="ok"><xdebug:message filename="file:///app/src/Cart.php" lineno="25"></xdebug:message></response>"#;

    const STACK: &str = r#"<?xml version="1.0" encoding="iso-8859-1"?>
<response xmlns="urn:debugger_protocol_v1" xmlns:xdebug="https://xdebug.org/dbgp/xdebug" command="stack_get" transaction_id="3"><stack where="App\Cart-&gt;add" level="0" type="file" filename="file:///app/src/Cart.php" lineno="25"></stack><stack where="{main}" level="1" type="file" filename="file:///app/public/index.php" lineno="33"></stack></response>"#;

    const CONTEXT: &str = r#"<?xml version="1.0" encoding="iso-8859-1"?>
<response xmlns="urn:debugger_protocol_v1" xmlns:xdebug="https://xdebug.org/dbgp/xdebug" command="context_get" transaction_id="4" context="0"><property name="$quantity" fullname="$quantity" type="int"><![CDATA[1]]></property><property name="$sku" fullname="$sku" type="string" size="6" encoding="base64"><![CDATA[S0ItMTAw]]></property><property name="$this" fullname="$this" type="object" classname="App\Cart" children="1" numchildren="3" page="0" pagesize="32"><property name="limit" fullname="$this-&gt;limit" facet="private" type="int"><![CDATA[10]]></property><property name="couponCode" fullname="$this-&gt;couponCode" facet="private" type="null"></property></property></response>"#;

    fn response(xml: &str) -> Response {
        match parse_message(xml).unwrap() {
            Message::Response(response) => response,
            other => panic!("not a response: {other:?}"),
        }
    }

    #[test]
    fn parses_init() {
        let Message::Init(init) = parse_message(INIT).unwrap() else {
            panic!("not an init");
        };
        assert_eq!(init.file_uri, "file:///app/public/index.php");
        assert_eq!(init.language_version.as_deref(), Some("8.5.13"));
        assert_eq!(
            (init.engine.as_str(), init.engine_version.as_str()),
            ("Xdebug", "3.5.3")
        );
        assert_eq!(init.app_id, "126623030437568");
        assert_eq!(init.ide_key.as_deref(), Some("phpr"));
    }

    #[test]
    fn parses_a_break() {
        let response = response(BREAK);
        assert_eq!(response.status, Some(Status::Break));
        assert_eq!(response.transaction_id, 2);
        assert_eq!(
            response.location,
            Some(Location {
                file_uri: "file:///app/src/Cart.php".into(),
                line: 25
            })
        );
    }

    #[test]
    fn parses_the_stack() {
        let response = response(STACK);
        assert_eq!(response.frames.len(), 2);
        assert_eq!(response.frames[0].function, "App\\Cart->add");
        assert_eq!(response.frames[0].location.line, 25);
        assert_eq!(response.frames[1].function, "{main}");
    }

    #[test]
    fn parses_variables_and_decodes_strings() {
        let properties = response(CONTEXT).properties;
        assert_eq!(properties[0].value.as_deref(), Some("1"));
        assert_eq!(properties[1].value.as_deref(), Some("KB-100"));
        let this = &properties[2];
        assert_eq!(this.class_name.as_deref(), Some("App\\Cart"));
        assert_eq!(this.num_children, 3);
        assert_eq!(this.value, None);
        assert_eq!(this.children[0].full_name, "$this->limit");
        assert_eq!(this.children[1].value, None, "null has no value");
    }

    #[test]
    fn parses_errors() {
        let xml = r#"<response xmlns="urn:debugger_protocol_v1" command="breakpoint_set" transaction_id="7"><error code="5"><message><![CDATA[command is not available]]></message></error></response>"#;
        assert_eq!(
            response(xml).error,
            Some((5, "command is not available".to_owned()))
        );
    }

    #[test]
    fn other_packets_are_ignored_and_garbage_is_an_error() {
        let stream = r#"<stream xmlns="urn:debugger_protocol_v1" type="stdout"/>"#;
        assert_eq!(parse_message(stream).unwrap(), Message::Other);
        assert!(parse_message("not xml").is_err());
        assert!(parse_message(r#"<response command="run"/>"#).is_err());
    }
}
