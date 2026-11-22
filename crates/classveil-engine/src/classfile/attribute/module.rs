//! Module declaration attributes (JRX-M1-006 §6.19, Java 9+).

use serde::Serialize;

use crate::classfile::binary::ClassReader;
use crate::classfile::constant_pool::ConstantPoolIndex;
use crate::classfile::error::ClassParseError;
use crate::classfile::limits::AllocationBudget;

/// One `requires` entry of the Module attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModuleRequire {
    /// Module entry of the required module.
    pub requires_index: ConstantPoolIndex,
    /// Requires flags (transitive/static/phase).
    pub requires_flags: u16,
    /// Utf8 entry of the required version; `None` (index 0) when absent.
    pub requires_version_index: Option<ConstantPoolIndex>,
}

/// One `exports` entry of the Module attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModuleExport {
    /// Package entry of the exported package.
    pub exports_index: ConstantPoolIndex,
    /// Exports flags.
    pub exports_flags: u16,
    /// Module entries of the export targets (empty = unqualified).
    pub exports_to_index: Vec<ConstantPoolIndex>,
}

/// One `opens` entry of the Module attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModuleOpen {
    /// Package entry of the opened package.
    pub opens_index: ConstantPoolIndex,
    /// Opens flags.
    pub opens_flags: u16,
    /// Module entries of the open targets (empty = unqualified).
    pub opens_to_index: Vec<ConstantPoolIndex>,
}

/// One `provides` entry of the Module attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModuleProvide {
    /// Class entry of the service type.
    pub provides_index: ConstantPoolIndex,
    /// Class entries of the service implementations.
    pub provides_with_index: Vec<ConstantPoolIndex>,
}

/// Module attribute (module declaration).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModuleAttribute {
    /// Module entry of this module's name.
    pub module_name_index: ConstantPoolIndex,
    /// Module flags (open/synthetic/mandated).
    pub module_flags: u16,
    /// Utf8 entry of the module version; `None` (index 0) when absent.
    pub module_version_index: Option<ConstantPoolIndex>,
    /// Required modules.
    pub requires: Vec<ModuleRequire>,
    /// Exported packages.
    pub exports: Vec<ModuleExport>,
    /// Opened packages.
    pub opens: Vec<ModuleOpen>,
    /// Class entries of used services.
    pub uses: Vec<ConstantPoolIndex>,
    /// Provided services.
    pub provides: Vec<ModuleProvide>,
}

/// Parses a Module payload.
pub fn parse_module(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<ModuleAttribute, ClassParseError> {
    let module_name_index = ConstantPoolIndex(reader.read_u2()?);
    let module_flags = reader.read_u2()?;
    let version_raw = reader.read_u2()?;

    let requires_count = reader.read_u2()?;
    budget.charge(u64::from(requires_count) * std::mem::size_of::<ModuleRequire>() as u64)?;
    let mut requires = Vec::with_capacity(requires_count as usize);
    for _ in 0..requires_count {
        let requires_index = ConstantPoolIndex(reader.read_u2()?);
        let requires_flags = reader.read_u2()?;
        let version_raw = reader.read_u2()?;
        requires.push(ModuleRequire {
            requires_index,
            requires_flags,
            requires_version_index: (version_raw != 0).then_some(ConstantPoolIndex(version_raw)),
        });
    }

    let exports = parse_package_entries(reader, budget)?
        .into_iter()
        .map(|(index, flags, to)| ModuleExport {
            exports_index: index,
            exports_flags: flags,
            exports_to_index: to,
        })
        .collect();
    let opens = parse_package_entries(reader, budget)?
        .into_iter()
        .map(|(index, flags, to)| ModuleOpen {
            opens_index: index,
            opens_flags: flags,
            opens_to_index: to,
        })
        .collect();

    let uses_count = reader.read_u2()?;
    budget.charge(u64::from(uses_count) * 2)?;
    let mut uses = Vec::with_capacity(uses_count as usize);
    for _ in 0..uses_count {
        uses.push(ConstantPoolIndex(reader.read_u2()?));
    }

    let provides_count = reader.read_u2()?;
    budget.charge(u64::from(provides_count) * std::mem::size_of::<ModuleProvide>() as u64)?;
    let mut provides = Vec::with_capacity(provides_count as usize);
    for _ in 0..provides_count {
        let provides_index = ConstantPoolIndex(reader.read_u2()?);
        let with_count = reader.read_u2()?;
        budget.charge(u64::from(with_count) * 2)?;
        let mut provides_with_index = Vec::with_capacity(with_count as usize);
        for _ in 0..with_count {
            provides_with_index.push(ConstantPoolIndex(reader.read_u2()?));
        }
        provides.push(ModuleProvide {
            provides_index,
            provides_with_index,
        });
    }

    Ok(ModuleAttribute {
        module_name_index,
        module_flags,
        module_version_index: (version_raw != 0).then_some(ConstantPoolIndex(version_raw)),
        requires,
        exports,
        opens,
        uses,
        provides,
    })
}

fn parse_package_entries(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<Vec<(ConstantPoolIndex, u16, Vec<ConstantPoolIndex>)>, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<ModuleExport>() as u64)?;
    let mut entries = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let index = ConstantPoolIndex(reader.read_u2()?);
        let flags = reader.read_u2()?;
        let to_count = reader.read_u2()?;
        budget.charge(u64::from(to_count) * 2)?;
        let mut to = Vec::with_capacity(to_count as usize);
        for _ in 0..to_count {
            to.push(ConstantPoolIndex(reader.read_u2()?));
        }
        entries.push((index, flags, to));
    }
    Ok(entries)
}

/// ModulePackages attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModulePackagesAttribute {
    /// Package entries of all packages in this module.
    pub packages: Vec<ConstantPoolIndex>,
}

/// Parses a ModulePackages payload.
pub fn parse_module_packages(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<ModulePackagesAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * 2)?;
    let mut packages = Vec::with_capacity(count as usize);
    for _ in 0..count {
        packages.push(ConstantPoolIndex(reader.read_u2()?));
    }
    Ok(ModulePackagesAttribute { packages })
}

/// ModuleMainClass attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModuleMainClassAttribute {
    /// Class entry of the main class.
    pub main_class_index: ConstantPoolIndex,
}

/// Parses a ModuleMainClass payload (must be exactly 2 bytes).
pub fn parse_module_main_class(
    reader: &mut ClassReader<'_>,
) -> Result<ModuleMainClassAttribute, ClassParseError> {
    Ok(ModuleMainClassAttribute {
        main_class_index: ConstantPoolIndex(reader.read_u2()?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget() -> AllocationBudget {
        AllocationBudget::new(1024 * 1024)
    }

    #[test]
    fn parses_full_module_declaration() {
        let mut bytes = Vec::new();
        bytes.extend([0, 1]); // module_name_index
        bytes.extend([0, 0x0020]); // module_flags (open)
        bytes.extend([0, 2]); // module_version_index
        bytes.extend([0, 1]); // requires_count
        bytes.extend([0, 3, 0, 0x0020, 0, 0]); // requires java.base transitive
        bytes.extend([0, 1]); // exports_count
        bytes.extend([0, 4, 0, 0, 0, 1, 0, 5]); // exports p to m
        bytes.extend([0, 1]); // opens_count
        bytes.extend([0, 6, 0, 0, 0, 0]); // opens q (unqualified)
        bytes.extend([0, 1]); // uses_count
        bytes.extend([0, 7]);
        bytes.extend([0, 1]); // provides_count
        bytes.extend([0, 8, 0, 1, 0, 9]); // provides S with I
        let module = parse_module(&mut ClassReader::new(&bytes), &mut budget()).unwrap();
        assert_eq!(module.module_name_index, ConstantPoolIndex(1));
        assert_eq!(module.module_flags, 0x0020);
        assert_eq!(module.module_version_index, Some(ConstantPoolIndex(2)));
        assert_eq!(module.requires.len(), 1);
        assert!(module.requires[0].requires_version_index.is_none());
        assert_eq!(
            module.exports[0].exports_to_index,
            vec![ConstantPoolIndex(5)]
        );
        assert!(module.opens[0].opens_to_index.is_empty());
        assert_eq!(module.uses, vec![ConstantPoolIndex(7)]);
        assert_eq!(
            module.provides[0].provides_with_index,
            vec![ConstantPoolIndex(9)]
        );
    }

    #[test]
    fn parses_empty_module() {
        let bytes = [0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let module = parse_module(&mut ClassReader::new(&bytes), &mut budget()).unwrap();
        assert!(module.requires.is_empty());
        assert!(module.exports.is_empty());
        assert!(module.opens.is_empty());
        assert!(module.uses.is_empty());
        assert!(module.provides.is_empty());
        assert!(module.module_version_index.is_none());
    }

    #[test]
    fn module_packages_and_main_class() {
        let packages =
            parse_module_packages(&mut ClassReader::new(&[0, 2, 0, 3, 0, 4]), &mut budget())
                .unwrap();
        assert_eq!(packages.packages.len(), 2);
        let main = parse_module_main_class(&mut ClassReader::new(&[0, 5])).unwrap();
        assert_eq!(main.main_class_index, ConstantPoolIndex(5));
    }

    #[test]
    fn truncated_module_fails() {
        let bytes = [0, 1, 0, 0, 0, 0, 0, 1, 0, 3];
        assert!(parse_module(&mut ClassReader::new(&bytes), &mut budget()).is_err());
    }
}
