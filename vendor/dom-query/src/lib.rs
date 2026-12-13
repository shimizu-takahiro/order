//! HTML operations used by Tauri codegen on Order's trusted, bundled pages.
//! The supported selectors correspond to the calls in tauri-utils and tauri-codegen.

#![forbid(unsafe_code)]

mod serialize;

use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ns, parse_document, Attribute, LocalName, ParseOpts, QualName};
use markup5ever_rcdom::{Handle, Node, NodeData, RcDom};
use std::cell::RefCell;
use std::rc::Rc;

pub struct Document {
    pub tree: Tree,
}

impl From<String> for Document {
    fn from(html: String) -> Self {
        let opts = ParseOpts {
            tree_builder: TreeBuilderOpts {
                scripting_enabled: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let dom = parse_document(RcDom::default(), opts).one(html);
        Self {
            tree: Tree { root: dom.document },
        }
    }
}

impl Document {
    pub fn head(&self) -> Option<NodeRef<'_>> {
        self.html_root().html_child("head")
    }

    pub fn html_root(&self) -> NodeRef<'_> {
        self.tree
            .node_ref(self.tree.root.clone())
            .html_child("html")
            .expect("document parser supplies an HTML root")
    }

    pub fn html(&self) -> String {
        serialize::document_html(&self.tree.root)
    }

    #[track_caller]
    pub fn select(&self, selector: &str) -> Selection<'_> {
        let selector = match selector {
            "script[src^='http']" => Selector::ExternalScript,
            "script[src]" => Selector::ScriptWithSource,
            "script:not(:empty)" => Selector::ScriptWithContent,
            "style" => Selector::Style,
            _ => panic!("Order's Tauri HTML adapter does not support selector {selector:?}"),
        };

        let nodes = descendants(&self.tree.root)
            .filter(|node| selector.matches(node))
            .map(|node| self.tree.node_ref(node))
            .collect();
        Selection { nodes }
    }
}

pub struct Tree {
    root: Handle,
}

impl Tree {
    pub fn new_element(&self, local: &str) -> NodeRef<'_> {
        self.node_ref(Node::new(NodeData::Element {
            name: QualName::new(None, ns!(html), LocalName::from(local)),
            attrs: RefCell::default(),
            template_contents: RefCell::default(),
            mathml_annotation_xml_integration_point: false,
        }))
    }

    fn node_ref(&self, node: Handle) -> NodeRef<'_> {
        NodeRef { node, tree: self }
    }
}

pub struct Selection<'a> {
    nodes: Vec<NodeRef<'a>>,
}

impl<'a> Selection<'a> {
    pub fn nodes(&self) -> &[NodeRef<'a>] {
        &self.nodes
    }

    pub fn iter(&self) -> std::slice::Iter<'_, NodeRef<'a>> {
        self.nodes.iter()
    }
}

pub struct NodeRef<'a> {
    node: Handle,
    tree: &'a Tree,
}

impl<'a> NodeRef<'a> {
    fn html_child(&self, tag: &str) -> Option<Self> {
        let children = self.node.children.borrow();
        children
            .iter()
            .find(|child| {
                matches!(&child.data, NodeData::Element { name, .. }
                    if name.ns == ns!(html) && &*name.local == tag)
            })
            .map(|node| self.tree.node_ref(node.clone()))
    }

    pub fn attr(&self, local: &str) -> Option<StrTendril> {
        self.attrs()
            .borrow()
            .iter()
            .find(|attr| &*attr.name.local == local)
            .map(|attr| attr.value.clone())
    }

    pub fn set_attr(&self, local: &str, value: &str) {
        let mut attrs = self.attrs().borrow_mut();
        if let Some(attr) = attrs.iter_mut().find(|attr| &*attr.name.local == local) {
            attr.value = value.into();
        } else {
            attrs.push(Attribute {
                name: QualName::new(None, ns!(), LocalName::from(local)),
                value: value.into(),
            });
        }
    }

    pub fn remove_attr(&self, local: &str) {
        self.attrs()
            .borrow_mut()
            .retain(|attr| &*attr.name.local != local);
    }

    fn attrs(&self) -> &RefCell<Vec<Attribute>> {
        let NodeData::Element { attrs, .. } = &self.node.data else {
            panic!("expected an element")
        };
        attrs
    }

    pub fn append_child(&self, child: &Self) {
        let index = self.node.children.borrow().len();
        self.insert_new_child(child, index);
    }

    pub fn prepend_child(&self, child: &Self) {
        self.insert_new_child(child, 0);
    }

    fn insert_new_child(&self, child: &Self, index: usize) {
        assert!(
            std::ptr::eq(self.tree, child.tree),
            "expected nodes from the same document"
        );
        let parent = child.node.parent.take();
        let detached = parent.is_none();
        child.node.parent.set(parent);
        assert!(detached, "expected a newly created child");
        assert!(
            !Rc::ptr_eq(&child.node, &self.node)
                && !descendants(&child.node).any(|node| Rc::ptr_eq(&node, &self.node)),
            "a node cannot contain itself"
        );
        self.node
            .children
            .borrow_mut()
            .insert(index, child.node.clone());
        child.node.parent.set(Some(Rc::downgrade(&self.node)));
    }

    pub fn set_text(&self, text: impl Into<StrTendril>) {
        let mut children = self.node.children.borrow_mut();
        for child in children.drain(..) {
            child.parent.set(None);
        }
        let text = text.into();
        if !text.is_empty() {
            let child = Node::new(NodeData::Text {
                contents: RefCell::new(text),
            });
            child.parent.set(Some(Rc::downgrade(&self.node)));
            children.push(child);
        }
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        for node in descendants(&self.node) {
            if let NodeData::Text { contents } = &node.data {
                text.push_str(&contents.borrow());
            }
        }
        text
    }
}

/// Walk the document in order. Template contents occupy separate documents.
fn descendants(root: &Handle) -> impl Iterator<Item = Handle> {
    let mut pending = root
        .children
        .borrow()
        .iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>();
    std::iter::from_fn(move || {
        let node = pending.pop()?;
        pending.extend(node.children.borrow().iter().rev().cloned());
        Some(node)
    })
}

enum Selector {
    ExternalScript,
    ScriptWithSource,
    ScriptWithContent,
    Style,
}

impl Selector {
    fn matches(&self, node: &Node) -> bool {
        let NodeData::Element { name, attrs, .. } = &node.data else {
            return false;
        };
        if matches!(self, Self::Style) {
            return &*name.local == "style";
        }
        if &*name.local != "script" {
            return false;
        }
        match self {
            Self::ExternalScript | Self::ScriptWithSource => attrs.borrow().iter().any(|attr| {
                attr.name.ns == ns!()
                    && &*attr.name.local == "src"
                    && (matches!(self, Self::ScriptWithSource) || attr.value.starts_with("http"))
            }),
            // Match dom_query's :empty semantics for Tauri's inline-script hashes.
            Self::ScriptWithContent => {
                node.children
                    .borrow()
                    .iter()
                    .any(|child| match &child.data {
                        NodeData::Element { .. } => true,
                        NodeData::Text { contents } => !contents.borrow().trim().is_empty(),
                        _ => false,
                    })
            }
            Self::Style => unreachable!(),
        }
    }
}
