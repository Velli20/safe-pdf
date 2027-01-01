//! Writing FDF.

use pdf_object_reader::{object_variant::ObjectVariant, text_string};
use pdf_object_writer::{
    DictionaryEncoder, ObjectSerializer, ObjectStore, ObjectWriteResult, TextString, ToPdfObject,
};

use crate::{
    error::FormDataResult,
    field_name_tree::NamedNode,
    form_data::{FormData, FormDataValue},
};

/// The version, and a comment that tells the file is not text.
const HEADER: &[u8] = b"%FDF-1.2\n%\xE2\xE3\xCF\xD3\n";

impl FormData {
    /// Writes the data as an FDF file.
    ///
    /// # Errors
    /// Fails when a name has too many parts.
    pub fn to_fdf(&self) -> FormDataResult<Vec<u8>> {
        let root = NamedNode::root(self)?;
        let mut objects = ObjectStore::numbered_above(0);
        let catalog = objects.add(&FdfRoot(&root))?;

        let mut file = HEADER.to_vec();
        let mut serializer = ObjectSerializer::new(&mut file);
        for (id, object) in objects.iter() {
            serializer.write_indirect_object(id, object)?;
        }
        serializer.write_token(b"trailer");
        serializer.end_line();
        let mut trailer = DictionaryEncoder::new(&mut objects);
        trailer.object(b"Root", ObjectVariant::Reference(catalog.id()));
        serializer.write_dictionary(&trailer.into_dictionary())?;
        file.extend_from_slice(b"\n%%EOF\n");
        Ok(file)
    }
}

/// The catalog of the file with all fields.
struct FdfRoot<'a>(&'a NamedNode<'a>);

impl ToPdfObject for FdfRoot<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut data = DictionaryEncoder::new(objects);
        data.entry(b"Fields", self.0.kids.as_slice())?;
        let data = data.finish();
        let mut catalog = DictionaryEncoder::new(objects);
        catalog.object(b"FDF", data);
        Ok(catalog.finish())
    }
}

/// The fields in a group are objects of their own, so that values are not nested deeply.
impl ToPdfObject for NamedNode<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut kids = Vec::with_capacity(self.kids.len());
        for kid in &self.kids {
            kids.push(ObjectVariant::Reference(objects.add(kid)?.id()));
        }
        let mut field = DictionaryEncoder::new(objects);
        field.entry(b"T", &TextString(self.name))?;
        field.optional(b"V", self.value)?;
        if !kids.is_empty() {
            field.object(b"Kids", ObjectVariant::Array(kids.into()));
        }
        Ok(field.finish())
    }
}

impl ToPdfObject for FormDataValue {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        match self {
            Self::State(state) => Ok(ObjectVariant::name_from_bytes(&text_string::encode(state))),
            Self::Text(text) => TextString(text).to_pdf_object(objects),
            Self::List(texts) => {
                let texts: Vec<_> = texts.iter().map(|text| TextString(text)).collect();
                texts.as_slice().to_pdf_object(objects)
            }
        }
    }
}
