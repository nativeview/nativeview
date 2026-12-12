//! Declarative `.mdx` component schemas and the [`ComponentRegistry`] validated against.

use std::collections::BTreeMap;

use crate::ast::PropValue;

/// Expected type of a declarative `.mdx` component prop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MdxPropType {
    /// UTF-8 string prop.
    String,
    /// Signed 64-bit integer prop.
    Int,
    /// Floating-point (or integer) numeric prop.
    Float,
    /// Boolean prop.
    Bool,
    /// Any prop value type.
    Any,
}

impl MdxPropType {
    /// Returns the canonical lowercase schema type name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Any => "any",
        }
    }

    /// Returns `true` if `val` satisfies this expected prop type.
    pub fn matches(self, val: &PropValue) -> bool {
        matches!(
            (self, val),
            (Self::Any, _)
                | (Self::String, PropValue::String(_))
                | (Self::Int, PropValue::Int(_))
                | (Self::Float, PropValue::Float(_) | PropValue::Int(_))
                | (Self::Bool, PropValue::Bool(_))
        )
    }
}

/// Schema specification for a single component prop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropSchema {
    /// Prop attribute name.
    pub name: String,
    /// Expected value type.
    pub ty: MdxPropType,
    /// Whether omitting this prop produces a validation error.
    pub required: bool,
}

impl PropSchema {
    /// Constructs a required prop schema.
    pub fn required(name: impl Into<String>, ty: MdxPropType) -> Self {
        Self {
            name: name.into(),
            ty,
            required: true,
        }
    }

    /// Constructs an optional prop schema.
    pub fn optional(name: impl Into<String>, ty: MdxPropType) -> Self {
        Self {
            name: name.into(),
            ty,
            required: false,
        }
    }
}

/// A string prop whose value must equal `child_prop` on one of the component's direct `<child>`
/// children (e.g. `<Tabs default>` naming a `<Tab label>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildPropRef {
    /// Referencing prop on the parent component.
    pub prop: String,
    /// Direct child component name.
    pub child: String,
    /// Child prop the reference must match.
    pub child_prop: String,
}

/// Schema specification for an allowed declarative `.mdx` component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentSchema {
    /// PascalCase component name.
    pub name: String,
    /// Declared prop schemas.
    pub props: Vec<PropSchema>,
    /// Whether child blocks inside paired tags are permitted.
    pub allow_children: bool,
    /// Whether undeclared props are tolerated without diagnostics.
    pub allow_unknown_props: bool,
    /// Props that must resolve to a direct child's prop value.
    pub child_refs: Vec<ChildPropRef>,
}

impl ComponentSchema {
    /// Creates a new schema for `name` allowing children and rejecting unknown props.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            props: Vec::new(),
            allow_children: true,
            allow_unknown_props: false,
            child_refs: Vec::new(),
        }
    }

    /// Appends a prop specification.
    pub fn with_prop(mut self, prop: PropSchema) -> Self {
        self.props.push(prop);
        self
    }

    /// Sets whether nested child blocks are allowed.
    pub fn allow_children(mut self, allow: bool) -> Self {
        self.allow_children = allow;
        self
    }

    /// Sets whether undeclared props are allowed.
    pub fn allow_unknown_props(mut self, allow: bool) -> Self {
        self.allow_unknown_props = allow;
        self
    }

    /// Requires string prop `prop`, when present, to equal `child_prop` on a direct `<child>`.
    pub fn with_child_ref(
        mut self,
        prop: impl Into<String>,
        child: impl Into<String>,
        child_prop: impl Into<String>,
    ) -> Self {
        self.child_refs.push(ChildPropRef {
            prop: prop.into(),
            child: child.into(),
            child_prop: child_prop.into(),
        });
        self
    }
}

/// Registry of allowed MDX components and their prop schemas.
#[derive(Debug, Clone, Default)]
pub struct ComponentRegistry {
    components: BTreeMap<String, ComponentSchema>,
}

impl ComponentRegistry {
    /// Creates an empty component registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a [`ComponentSchema`] by name.
    pub fn register(&mut self, schema: ComponentSchema) -> &mut Self {
        self.components.insert(schema.name.clone(), schema);
        self
    }

    /// Looks up a registered component schema by name.
    pub fn get(&self, name: &str) -> Option<&ComponentSchema> {
        self.components.get(name)
    }

    /// Pre-populated registry with standard `nativeview-docs` MDX components.
    pub fn with_default_docs_components() -> Self {
        let mut reg = Self::new();
        reg.register(
            ComponentSchema::new("Callout")
                .with_prop(PropSchema::optional("kind", MdxPropType::String))
                .with_prop(PropSchema::optional("title", MdxPropType::String)),
        );
        reg.register(
            ComponentSchema::new("Badge")
                .with_prop(PropSchema::required("label", MdxPropType::String))
                .with_prop(PropSchema::optional("tone", MdxPropType::String))
                .allow_children(false),
        );
        reg.register(
            ComponentSchema::new("Card")
                .with_prop(PropSchema::required("title", MdxPropType::String))
                .with_prop(PropSchema::optional("href", MdxPropType::String))
                .with_prop(PropSchema::optional("description", MdxPropType::String))
                .with_prop(PropSchema::optional("icon", MdxPropType::String)),
        );
        reg.register(
            ComponentSchema::new("Demo")
                .with_prop(PropSchema::required("id", MdxPropType::String))
                .with_prop(PropSchema::optional("hydrate", MdxPropType::String))
                .with_prop(PropSchema::optional("height", MdxPropType::Int))
                .with_prop(PropSchema::optional("title", MdxPropType::String)),
        );
        reg.register(
            ComponentSchema::new("Kbd")
                .with_prop(PropSchema::required("keys", MdxPropType::String))
                .allow_children(false),
        );
        reg.register(
            ComponentSchema::new("PlatformShowcase")
                .with_prop(PropSchema::required("demo", MdxPropType::String))
                .with_prop(PropSchema::optional("title", MdxPropType::String))
                .allow_children(false),
        );
        reg
    }
}
