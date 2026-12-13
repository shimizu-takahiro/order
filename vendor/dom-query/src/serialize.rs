use html5ever::serialize::{serialize, Serialize, SerializeOpts, Serializer, TraversalScope};
use html5ever::QualName;
use markup5ever_rcdom::{Handle, NodeData};
use std::io;

pub(super) fn document_html(root: &Handle) -> String {
    let mut result = Vec::new();
    let options = SerializeOpts {
        scripting_enabled: false,
        ..Default::default()
    };
    serialize(&mut result, &DocumentMarkup(root), options).expect("serialize HTML into memory");
    String::from_utf8(result).expect("HTML serializer writes UTF-8")
}

struct DocumentMarkup<'a>(&'a Handle);

enum Event {
    Visit(Handle),
    Close(QualName),
}

impl Serialize for DocumentMarkup<'_> {
    fn serialize<S: Serializer>(&self, writer: &mut S, _scope: TraversalScope) -> io::Result<()> {
        // The serializer supplies the HTML escaping and raw-text rules. Walk the
        // tree here so template fragments are emitted along with ordinary children.
        let mut pending = vec![Event::Visit(self.0.clone())];
        while let Some(event) = pending.pop() {
            let node = match event {
                Event::Visit(node) => node,
                Event::Close(name) => {
                    writer.end_elem(name)?;
                    continue;
                }
            };
            match &node.data {
                NodeData::Document => {
                    pending.extend(
                        node.children
                            .borrow()
                            .iter()
                            .rev()
                            .cloned()
                            .map(Event::Visit),
                    );
                }
                NodeData::Element {
                    name,
                    attrs,
                    template_contents,
                    ..
                } => {
                    writer.start_elem(
                        name.clone(),
                        attrs
                            .borrow()
                            .iter()
                            .map(|attr| (&attr.name, attr.value.as_ref())),
                    )?;
                    pending.push(Event::Close(name.clone()));
                    pending.extend(
                        node.children
                            .borrow()
                            .iter()
                            .rev()
                            .cloned()
                            .map(Event::Visit),
                    );
                    if let Some(template) = template_contents.borrow().as_ref() {
                        pending.push(Event::Visit(template.clone()));
                    }
                }
                NodeData::Doctype { name, .. } => writer.write_doctype(name)?,
                NodeData::Text { contents } => writer.write_text(&contents.borrow())?,
                NodeData::Comment { contents } => writer.write_comment(contents)?,
                NodeData::ProcessingInstruction { target, contents } => {
                    writer.write_processing_instruction(target, contents)?
                }
            }
        }
        Ok(())
    }
}
