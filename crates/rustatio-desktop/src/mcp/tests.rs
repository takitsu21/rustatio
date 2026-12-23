use super::tools;
use rustatio_mcp::catalog::TOOLS;

#[test]
fn exposes_the_expected_tools() {
    let tools = tools();
    let names: Vec<&str> = tools.iter().map(tauri_plugin_mcp_commands::ToolDef::name).collect();

    assert_eq!(names.len(), TOOLS.len());
    for spec in TOOLS {
        assert!(names.contains(&spec.name), "missing tool {}", spec.name);
    }
}

#[test]
fn list_instances_schema_is_an_object() {
    let tools = tools();
    let tool = tools.iter().find(|tool| tool.name() == "list_instances");
    assert!(tool.is_some());
    if let Some(tool) = tool {
        let schemas = tool.schemas();
        assert!(schemas.is_ok());
        if let Ok(schemas) = schemas {
            assert_eq!(schemas.input.get("type"), Some(&serde_json::json!("object")));
        }
    }
}
