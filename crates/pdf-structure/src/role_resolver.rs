//! Finds out what the structure types of a document stand for.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ObjectSource, ReadResult,
    dictionary::Dictionary, object_kind::ObjectKind, pdf_name::PdfName,
};

use crate::{element_entries::Namespace, structure_role::StructureRole};

/// How many types are followed to a standard one. Damaged documents can map them in circles.
const LONGEST_CHAIN: usize = 16;

/// The types of a document's own, with those they are treated as.
#[derive(Default)]
pub(crate) struct RoleResolver {
    /// The names of the types, by the names of those mapped to them.
    pub(crate) roles: Dictionary,
}

/// The type another is mapped to.
struct MappedType(PdfName);

/// A name, or an array of a name and its namespace.
impl FromPdfObject for MappedType {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if context.object().kind() != ObjectKind::Array {
            return Ok(Self(context.decode()?));
        }
        Ok(Self(context.array()?.at(0)?))
    }
}

/// What a structure type stands for.
pub(crate) struct ResolvedRole {
    /// The type.
    pub(crate) role: StructureRole,
    /// Whether it leads to a type that PDF 1.7 defines, or to one of its own namespace.
    pub(crate) is_mapped: bool,
}

impl RoleResolver {
    /// What the type `name` of `namespace` stands for.
    pub(crate) fn resolve<S: ObjectSource>(
        &self,
        name: &PdfName,
        namespace: Option<&Namespace>,
        reader: &ObjectReader<S>,
    ) -> ResolvedRole {
        let mut chain = vec![name.clone()];
        let namespace_roles = namespace.map(|namespace| &namespace.roles);
        while let Some(last) = chain.last()
            && chain.len() < LONGEST_CHAIN
        {
            let own = namespace_roles.and_then(|roles| reader.lenient(roles, last));
            let mapped: Option<MappedType> = own.or_else(|| reader.lenient(&self.roles, last));
            let Some(MappedType(next)) = mapped else {
                break;
            };
            let known = StructureRole::from_standard_name(last);
            let is_expected = known.is_some_and(|role| role.is_mapped_to(&next));
            if is_expected || chain.contains(&next) {
                break;
            }
            chain.push(next);
        }
        let Some(last) = chain.pop() else {
            return ResolvedRole {
                role: StructureRole::Unknown(name.clone()),
                is_mapped: false,
            };
        };
        let standard = StructureRole::from_standard_name(&last);
        let is_known = standard
            .as_ref()
            .is_some_and(|role| role.mapped_to().is_none());
        let is_mapped = is_known
            || namespace.is_some()
            || reader.lenient::<MappedType>(&self.roles, &last).is_some();
        let standard = standard.unwrap_or(StructureRole::Unknown(last));
        let role = chain
            .into_iter()
            .rev()
            .fold(standard, |standard, name| StructureRole::Custom {
                name,
                standard: Box::new(standard),
            });
        ResolvedRole { role, is_mapped }
    }
}
