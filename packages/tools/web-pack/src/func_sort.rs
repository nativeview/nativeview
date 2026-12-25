//! Size-sorted function order: similar functions end up next to each other, which brotli and gzip
//! compress better than link order.

use std::convert::Infallible;
use std::error::Error as _;

use wasm_encoder::reencode::{Error, Reencode, utils};
use wasm_encoder::{CodeSection, FunctionSection, Module};
use wasmparser::{
    CodeSectionReader, CustomSectionReader, FunctionBody, FunctionSectionReader, Parser, Payload,
    TypeRef,
};

/// Orders the defined functions of a core module by instruction count (stable: equal sizes keep
/// link order) and renumbers every reference to them. Returns the module and the function count.
///
/// Custom sections that address functions or code offsets (`name`, `linking`, `reloc.*`, DWARF,
/// code metadata, source maps) describe the old order and are dropped.
pub fn sort_funcs(wasm: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let mut sorter = FuncSorter::plan(wasm).map_err(describe)?;
    let mut module = Module::new();
    sorter
        .parse_core_module(&mut module, Parser::new(0), wasm)
        .map_err(describe)?;
    Ok((module.finish(), sorter.order.len()))
}

struct FuncSorter {
    imported: u32,
    /// Old defined index at each new position.
    order: Vec<u32>,
    /// New defined index of each old one.
    position: Vec<u32>,
}

impl FuncSorter {
    fn plan(wasm: &[u8]) -> Result<Self, Error> {
        let mut imported = 0;
        let mut declared = 0;
        let mut sizes = Vec::new();
        for payload in Parser::new(0).parse_all(wasm) {
            match payload? {
                Payload::ImportSection(section) => {
                    for import in section {
                        imported += u32::from(matches!(import?.ty, TypeRef::Func(_)));
                    }
                }
                Payload::FunctionSection(section) => declared = section.count() as usize,
                Payload::CodeSectionEntry(body) => sizes.push(size(&body)?),
                _ => {}
            }
        }
        if declared != sizes.len() {
            return Err(Error::InvalidCodeSectionSize);
        }
        let mut order: Vec<u32> = (0..sizes.len() as u32).collect();
        order.sort_by_key(|&old| sizes[old as usize]);
        let mut position = vec![0; order.len()];
        for (new, &old) in order.iter().enumerate() {
            position[old as usize] = new as u32;
        }
        Ok(Self { imported, order, position })
    }
}

fn size(body: &FunctionBody<'_>) -> Result<usize, Error> {
    let mut size = usize::from(body.get_locals_reader()?.get_count() > 0);
    let mut operators = body.get_operators_reader()?;
    while !operators.eof() {
        operators.read()?;
        size += 1;
    }
    Ok(size)
}

fn describe(error: Error) -> String {
    match error.source() {
        Some(cause) => format!("sorting functions by size failed: {error}: {cause}"),
        None => format!("sorting functions by size failed: {error}"),
    }
}

fn describes_old_order(custom_section: &str) -> bool {
    matches!(custom_section, "name" | "linking" | "sourceMappingURL" | "external_debug_info")
        || ["reloc.", ".debug_", "metadata.code."]
            .iter()
            .any(|prefix| custom_section.starts_with(prefix))
}

impl Reencode for FuncSorter {
    type Error = Infallible;

    fn function_index(&mut self, func: u32) -> u32 {
        match func.checked_sub(self.imported) {
            // An index past the last function stays invalid instead of panicking here.
            Some(old) => self.position.get(old as usize).map_or(func, |new| self.imported + new),
            None => func,
        }
    }

    fn parse_function_section(
        &mut self,
        functions: &mut FunctionSection,
        section: FunctionSectionReader<'_>,
    ) -> Result<(), Error> {
        let types = section.into_iter().collect::<Result<Vec<_>, _>>()?;
        for &old in &self.order {
            functions.function(types[old as usize]);
        }
        Ok(())
    }

    fn parse_code_section(
        &mut self,
        code: &mut CodeSection,
        section: CodeSectionReader<'_>,
    ) -> Result<(), Error> {
        let bodies = section.into_iter().collect::<Result<Vec<_>, _>>()?;
        for new in 0..self.order.len() {
            let old = self.order[new] as usize;
            self.parse_function_body(code, bodies[old].clone())?;
        }
        Ok(())
    }

    fn parse_custom_section(
        &mut self,
        module: &mut Module,
        section: CustomSectionReader<'_>,
    ) -> Result<(), Error> {
        if describes_old_order(section.name()) {
            return Ok(());
        }
        utils::parse_custom_section(self, module, section)
    }
}
