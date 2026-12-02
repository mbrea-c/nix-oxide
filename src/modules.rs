use crate::check::{Types, declared_types};
use crate::parser::parse;
use crate::project::{Buffers, absolute};
use crate::syntax::{Error, File, Result, Span, Type};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Api {
    pub version: u32,
    pub modules: BTreeMap<String, Types>,
    pub outputs: Type,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requires: BTreeMap<String, Type>,
}

#[derive(Clone, Default)]
pub struct Context {
    pub root: Option<PathBuf>,
    pub inputs: BTreeMap<String, Api>,
    pub originals: BTreeMap<String, Api>,
}

pub fn package_root(path: &Path) -> Option<&Path> {
    path.parent()?
        .ancestors()
        .find(|p| p.join("package.yax").is_file())
}

pub fn source_path(file: &Path, name: &str, root: Option<&Path>, span: &Span) -> Result<PathBuf> {
    if let Some(tail) = name.strip_prefix("pkg/") {
        let root = package_root(file)
            .or(root)
            .ok_or_else(|| Error::at(span.clone(), "pkg/ requires an owning package.yax"))?;
        let path = absolute(&root.join(tail));
        if !path.starts_with(root) {
            return Err(Error::at(span.clone(), "pkg/ path escapes its package"));
        }
        Ok(path)
    } else {
        let path = absolute(&file.parent().unwrap().join(name));
        if root.is_some_and(|r| !path.starts_with(r)) {
            return Err(Error::at(
                span.clone(),
                format!("{name} escapes its package. Declare an input for external sources"),
            ));
        }
        Ok(path)
    }
}

pub fn source(buffers: &Buffers, path: &Path) -> Result<String> {
    buffers.get(path).cloned().map(Ok).unwrap_or_else(|| {
        std::fs::read_to_string(path)
            .map_err(|e| Error::at(0..0, format!("{}: {e}", path.display())))
    })
}

fn parse_module(buffers: &Buffers, path: &Path, site: &Span) -> Result<File> {
    let text = source(buffers, path).map_err(|e| Error::at(site.clone(), e.message))?;
    parse(&text).map_err(|err| {
        let (line, col) = crate::project::position(&text, err.span.start);
        Error::at(
            site.clone(),
            format!(
                "{}:{}:{}: {}",
                path.display(),
                line + 1,
                col + 1,
                err.message
            ),
        )
    })
}

fn child(root: &Path, module: &[String]) -> PathBuf {
    if module.is_empty() {
        root.join("package.yax")
    } else {
        root.join(module.iter().collect::<PathBuf>())
            .with_extension("yax")
    }
}

impl Context {
    pub fn input_types(&self) -> Types {
        let mut types: Types = self
            .inputs
            .iter()
            .map(|(name, api)| (name.clone(), api.outputs.clone()))
            .collect();
        types.insert("self".into(), Type::Dyn);
        types
    }

    pub fn imported(
        &self,
        file: &File,
        path: &Path,
        buffers: &Buffers,
        active: &mut BTreeSet<PathBuf>,
    ) -> Result<Types> {
        let mut imported = Types::new();
        for item in &file.imports {
            let fail = |m: String| Error::at(item.span.clone(), m);
            let types = if item.path[0] == "input" {
                let api = self
                    .inputs
                    .get(&item.path[1])
                    .ok_or_else(|| fail(format!("no typed input {}", item.path[1])))?;
                api.modules
                    .get(&item.path[2..].join("::"))
                    .cloned()
                    .ok_or_else(|| {
                        fail(format!("unknown public module {}", item.path.join("::")))
                    })?
            } else {
                let root = package_root(path)
                    .or(self.root.as_deref())
                    .ok_or_else(|| fail("pkg:: requires package.yax".into()))?;
                let module = &item.path[1..];
                let mut target = root.join("package.yax");
                for (i, name) in module.iter().enumerate() {
                    let parent = parse_module(buffers, &target, &item.span)?;
                    let public = parent
                        .modules
                        .get(name)
                        .ok_or_else(|| fail(format!("undeclared module {name}")))?;
                    if !public
                        && i != 0
                        && path != target
                        && !path.starts_with(target.with_extension(""))
                    {
                        return Err(fail(format!("private module {name}")));
                    }
                    target = child(root, &module[..=i]);
                }
                if !active.insert(target.clone()) || target == path {
                    return Err(fail(format!(
                        "cyclic type import through {}",
                        target.display()
                    )));
                }
                let provider = parse_module(buffers, &target, &item.span)?;
                let mut types = declared_types(
                    &provider,
                    self.imported(&provider, &target, buffers, active)
                        .map_err(|e| fail(format!("{}: {}", target.display(), e.message)))?,
                )
                .map_err(|e| fail(format!("{}: {}", target.display(), e.message)))?;
                if !path.starts_with(target.with_extension(""))
                    && target != root.join("package.yax")
                {
                    types.retain(|name, _| provider.public.contains(name));
                }
                active.remove(&target);
                types
            };
            for name in &item.names {
                let ty = types.get(&name.name).ok_or_else(|| {
                    Error::at(
                        name.span.clone(),
                        format!(
                            "{} does not export type {}",
                            item.path.join("::"),
                            name.name
                        ),
                    )
                })?;
                imported.insert(name.name.clone(), ty.clone());
            }
        }
        Ok(imported)
    }

    pub fn module_files(&self, buffers: &Buffers) -> Result<Vec<(String, PathBuf, bool)>> {
        let Some(root) = &self.root else {
            return Ok(vec![]);
        };
        let mut todo = vec![(Vec::<String>::new(), true)];
        let mut files = Vec::new();
        let mut seen = BTreeSet::new();
        while let Some((names, public)) = todo.pop() {
            let path = child(root, &names);
            if !absolute(&path).starts_with(root) || !seen.insert(absolute(&path)) {
                return Err(Error::at(
                    0..0,
                    format!("overlapping or external module {}", path.display()),
                ));
            }
            let file = parse_module(buffers, &path, &(0..0))?;
            for (name, visible) in &file.modules {
                let mut n = names.clone();
                n.push(name.clone());
                todo.push((n, public && *visible));
            }
            files.push((names.join("::"), path, public));
        }
        Ok(files)
    }
}
