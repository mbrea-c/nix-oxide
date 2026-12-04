use super::*;
use crate::check::{
    Types, accepts,
    config::{Facts, Node, OptionPath, Policy, Specialization, Write},
};
use crate::syntax::Error;

type Arguments = Option<Types>;
type Member = (Node, Arguments);

#[derive(Clone, Default)]
struct Checked {
    facts: BTreeMap<Node, Vec<Facts>>,
    scopes: BTreeMap<Node, Vec<crate::check::config::Scope>>,
}

#[derive(Default)]
struct Instance {
    modules: Vec<Member>,
    writes: Vec<(Node, Write)>,
    children: BTreeMap<OptionPath, Instance>,
    policies: BTreeMap<OptionPath, Option<Policy>>,
    destinations: BTreeMap<OptionPath, crate::check::config::Destination>,
    open: bool,
    partial: bool,
}

fn dotted(prefix: &[String], path: &[String]) -> String {
    prefix
        .iter()
        .chain(path)
        .cloned()
        .collect::<Vec<_>>()
        .join(".")
}

impl Project<'_> {
    pub fn check_named(&mut self, entry: &Path, name: &str) -> Result<(), String> {
        let pieces = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        let path = if pieces.len() == 1 {
            entry.to_owned()
        } else {
            let site = self
                .context
                .config_exports
                .get(&pieces)
                .ok_or_else(|| format!("unknown module {name}"))?;
            site.path(&self.context)
        };
        let text = crate::modules::source(self.buffers, &path).map_err(|e| e.message)?;
        let file = parse(&text).map_err(|e| e.message)?;
        let decl = file
            .config_modules
            .get(pieces.last().unwrap())
            .ok_or_else(|| format!("unknown module {name}"))?;
        self.load(&path, &path.with_extension("nix"))
            .map_err(|d| d.render())?;
        self.validate_module(
            &(path.clone(), decl.span.start),
            &path,
            &mut |_, _| {},
            false,
        )
        .map_err(|d| d.render())
    }

    fn diagnostic(&self, node: &Node, span: &Span, msg: String) -> Diagnostic {
        Diagnostic {
            path: node.0.clone(),
            error: Error::at(span.clone(), msg),
            source: crate::modules::source(self.buffers, &node.0).unwrap_or_default(),
        }
    }

    pub(super) fn validate_module(
        &mut self,
        root: &Node,
        report_path: &Path,
        report: &mut ReportType<'_>,
        partial: bool,
    ) -> Result<(), Diagnostic> {
        let mut instance = Instance {
            partial,
            ..Default::default()
        };
        instance.modules.push((root.clone(), None));
        self.collect_instance(&mut instance, &[], &mut BTreeSet::new())?;
        self.check_instance(&instance, &[], report_path, report, &mut Checked::default())
    }

    fn collect_instance(
        &self,
        instance: &mut Instance,
        prefix: &[String],
        ancestors: &mut BTreeSet<Node>,
    ) -> Result<(), Diagnostic> {
        let mut pending = std::mem::take(&mut instance.modules);
        let mut included = BTreeSet::new();
        let mut names = BTreeMap::new();
        while let Some((node, parent)) = pending.pop() {
            let Some(facts) = self.facts.get(&node) else {
                return Err(self.diagnostic(
                    &node,
                    &(node.1..node.1),
                    "missing native module signature".into(),
                ));
            };
            if ancestors.contains(&node) {
                return Err(self.diagnostic(
                    &node,
                    &(node.1..node.1),
                    format!("recursive submodule selection at {}", prefix.join(".")),
                ));
            }
            if let (Some(provided), Some(required)) = (&parent, &facts.contract)
                && let Some((name, ty)) = required.iter().find(|(k, t)| {
                    !provided
                        .get(*k)
                        .is_some_and(|v| crate::check::satisfies(t, v))
                })
            {
                return Err(self.diagnostic(
                    &node,
                    &(node.1..node.1),
                    format!(
                        "{} requires argument {name}: {ty} unavailable at this destination",
                        prefix.join(".")
                    ),
                ));
            }
            let args = facts.contract.clone().or(parent);
            if instance.modules.contains(&(node.clone(), args.clone())) {
                continue;
            }
            instance.modules.push((node.clone(), args.clone()));
            if included.insert(node.clone()) {
                if let Some(id) = &facts.identity
                    && let Some(other) = names.insert(id, node.0.clone())
                {
                    return Err(self.diagnostic(
                        &node,
                        &(node.1..node.1),
                        format!(
                            "duplicate module {} at {} and {}",
                            id.1,
                            other.display(),
                            node.0.display()
                        ),
                    ));
                }
                for (path, schema) in &facts.destinations {
                    let dest = instance.destinations.entry(path.clone()).or_default();
                    if dest.args.is_some() && schema.args.is_some() && dest.args != schema.args {
                        return Err(self.diagnostic(
                            &node,
                            &(node.1..node.1),
                            format!(
                                "incompatible submodule arguments at {}",
                                dotted(prefix, path)
                            ),
                        ));
                    }
                    if schema.args.is_some() {
                        dest.args.clone_from(&schema.args);
                    }
                    dest.bases.extend(schema.bases.iter().cloned());
                }
                for (path, policy) in &facts.options {
                    let previous = instance.policies.entry(path.clone()).or_default();
                    if policy.is_some() && previous.is_some() && policy != previous {
                        return Err(self.diagnostic(
                            &node,
                            &(node.1..node.1),
                            format!("incompatible merge policies for {}", dotted(prefix, path)),
                        ));
                    }
                    if policy.is_some() {
                        *previous = *policy;
                    }
                    if path.is_empty() && policy.is_none() {
                        instance.open = true;
                    }
                }
                instance
                    .writes
                    .extend(facts.writes.iter().cloned().map(|w| (node.clone(), w)));
            }
            for (target, span) in &facts.imports {
                let Some(child) = target else {
                    instance.open = true;
                    continue;
                };
                if let Some(args) = &args
                    && let Some(requires) = self.facts.get(child).and_then(|f| f.contract.as_ref())
                {
                    for (name, ty) in requires {
                        if !args
                            .get(name)
                            .is_some_and(|v| crate::check::satisfies(ty, v))
                        {
                            let source = child.0.display();
                            let message = format!(
                                "module in {source} requires argument {name}: {ty} unavailable from the importing contract"
                            );
                            return Err(self.diagnostic(&node, span, message));
                        }
                    }
                }
                pending.push((child.clone(), args.clone()));
            }
        }
        for (_, write) in &instance.writes {
            if let [section, args, name, ..] = write.path.as_slice()
                && section == "_module"
                && args == "args"
            {
                for (node, _) in &instance.modules {
                    if let Some(span) = self.facts[node].import_args.get(name) {
                        return Err(self.diagnostic(
                            node,
                            span,
                            format!("_module.args.{name} is unavailable during import selection"),
                        ));
                    }
                }
            }
        }
        let deferred = instance.deferred_selections();
        // Resolve reads of deferred options in the writer's scope, before a dotted
        // definition crosses into a different instance with its own config.
        let mut writes = Vec::new();
        for (node, mut write) in std::mem::take(&mut instance.writes) {
            if let Some(targets) = write.config_read.take().and_then(|key| deferred.get(&key)) {
                writes.extend(targets.iter().map(|target| {
                    let mut selected = write.clone();
                    selected.module = Some(target.clone());
                    (node.clone(), selected)
                }));
            } else {
                writes.push((node, write));
            }
        }
        let mut local = Vec::new();
        for (node, write) in writes {
            let policy = (1..=write.path.len())
                .find_map(|i| instance.policies.get(&write.path[..i]).map(|p| (i, *p)));
            let boundary = match policy {
                Some((i, Some(Policy::Submodule))) => Some(i),
                Some((i, Some(Policy::AttrsOfSubmodules))) if write.path.len() > i => Some(i + 1),
                None if instance.open && write.module.is_some() => Some(write.path.len()),
                _ => None,
            };
            if let Some(i) = boundary {
                let child = instance
                    .children
                    .entry(write.path[..i].to_vec())
                    .or_default();
                let dest =
                    policy.and_then(|(len, _)| instance.destinations.get(&write.path[..len]));
                let args = dest.and_then(|d| d.args.clone());
                if let Some(schema) = dest {
                    for base in &schema.bases {
                        if let Some(base) = base {
                            child.modules.push((base.clone(), args.clone()));
                        } else {
                            child.open = true;
                        }
                    }
                }
                child.partial = instance.partial;
                if policy.is_none() {
                    child.open = true;
                }
                let mut write = write;
                write.path = write.path[i..].to_vec();
                if let Some(target) = &write.module
                    && write.path.is_empty()
                {
                    child.modules.push((target.clone(), args));
                } else {
                    child.writes.push((node, write));
                }
            } else {
                local.push((node, write));
            }
        }
        instance.writes = local;
        ancestors.extend(included.iter().cloned());
        for (key, child) in &mut instance.children {
            let dest: Vec<_> = prefix.iter().chain(key).cloned().collect();
            self.collect_instance(child, &dest, ancestors)?;
        }
        for n in included {
            ancestors.remove(&n);
        }
        Ok(())
    }

    fn check_instance(
        &mut self,
        instance: &Instance,
        prefix: &[String],
        report_path: &Path,
        report: &mut ReportType<'_>,
        checked: &mut Checked,
    ) -> Result<(), Diagnostic> {
        let config = instance.readable();
        for (node, args) in &instance.modules {
            self.pending_modules.remove(node);
            let facts = &self.facts[node];
            let outer = facts
                .parent
                .and_then(|start| checked.scopes.get(&(node.0.clone(), start)))
                .cloned()
                .unwrap_or_default();
            if outer.is_empty()
                && (facts.requested.is_empty()
                    || (!facts.requested.contains("config") && args.is_none()))
            {
                checked
                    .facts
                    .entry(node.clone())
                    .or_default()
                    .push(facts.clone());
                continue;
            }
            let spec = Specialization {
                args: args.clone(),
                config: Some(instance.config_for(&config, &self.facts[node], args.as_ref())),
            };
            let text = crate::modules::source(self.buffers, &node.0)
                .map_err(|e| self.diagnostic(node, &e.span, e.message.clone()))?;
            let mut file =
                parse(&text).map_err(|e| self.diagnostic(node, &e.span, e.message.clone()))?;
            if node.0.file_name().is_some_and(|n| n == "package.yax") {
                crate::check::retain_outputs(&mut file.body);
            }
            let context = self.module_contexts[&node.0].clone();
            let output = self.files[&node.0].output.clone();
            let scopes = if outer.is_empty() {
                vec![Default::default()]
            } else {
                outer
            };
            for mut scope in scopes {
                scope.insert(node.1, spec.clone());
                let compiled = self
                    .analyze(
                        &file,
                        &node.0,
                        &output,
                        &text,
                        &mut |s, t| {
                            if report_path == node.0 {
                                report(s, t);
                            }
                        },
                        &context,
                        Some(&scope),
                    )
                    .map_err(|e| {
                        self.diagnostic(
                            node,
                            &e.span,
                            if prefix.is_empty() {
                                e.message.clone()
                            } else {
                                format!("{}: {}", prefix.join("."), e.message)
                            },
                        )
                    })?;
                if let Some(facts) = compiled.facts.get(&node.1) {
                    checked
                        .facts
                        .entry(node.clone())
                        .or_default()
                        .push(facts.clone());
                }
                checked.scopes.entry(node.clone()).or_default().push(scope);
            }
        }
        for (node, write) in &instance.writes {
            let name = dotted(prefix, &write.path);
            if let Some(policy) = instance.policies.get(&write.path) {
                if let Some(policy) = policy {
                    let expected = policy.write_type();
                    for actual in checked
                        .facts
                        .get(node)
                        .into_iter()
                        .flatten()
                        .filter_map(|f| {
                            f.writes
                                .iter()
                                .find(|w| w.span == write.span && w.origin == write.origin)
                        })
                        .map(|w| &w.ty)
                        .chain(std::iter::once(&write.ty))
                    {
                        if (*policy == Policy::DeferredModule
                            && !crate::check::config::module_type(actual))
                            || (*policy == Policy::AttrsOfSubmodules
                                && !matches!(actual, Type::Dyn | Type::Record(_) | Type::Attrs(_)))
                            || !accepts(&expected, actual)
                            || (write.module.is_some() && *policy != Policy::DeferredModule)
                        {
                            return Err(self.diagnostic(
                                node,
                                &write.span,
                                format!("option {name} expects {expected}, found {actual}"),
                            ));
                        }
                    }
                } else {
                    self.unchecked
                        .insert(format!("unchecked option {name} (foreign declaration)"));
                }
            } else if write.path.starts_with(&["_module".into(), "args".into()]) {
                continue;
            } else if write.path.is_empty() {
                if !matches!(write.ty, Type::Dyn | Type::Record(_) | Type::OpenRecord(_)) {
                    return Err(self.diagnostic(
                        node,
                        &write.span,
                        format!(
                            "module config requires an attribute set, found {}",
                            write.ty
                        ),
                    ));
                }
            } else if let Some((at, policy)) = (1..write.path.len()).find_map(|i| {
                instance
                    .policies
                    .get(&write.path[..i])
                    .and_then(|v| v.map(|p| (i, p)))
            }) {
                return Err(self.diagnostic(
                    node,
                    &write.span,
                    format!(
                        "cannot define {name} below {} ({policy:?})",
                        dotted(prefix, &write.path[..at])
                    ),
                ));
            } else if !instance.partial
                && !instance.open
                && !(1..write.path.len())
                    .any(|i| instance.policies.get(&write.path[..i]) == Some(&None))
            {
                return Err(self.diagnostic(
                    node,
                    &write.span,
                    format!("no option declaration for {name}"),
                ));
            } else if instance.open {
                self.unchecked
                    .insert(format!("unchecked option {name} (foreign module)"));
            }
        }
        for (key, child) in &instance.children {
            let dest: Vec<_> = prefix.iter().chain(key).cloned().collect();
            self.check_instance(child, &dest, report_path, report, &mut checked.clone())?;
        }
        Ok(())
    }
}

impl Instance {
    fn deferred_selections(&self) -> BTreeMap<OptionPath, BTreeSet<Node>> {
        let mut selections = BTreeMap::<OptionPath, BTreeSet<Node>>::new();
        let mut users = BTreeMap::<&OptionPath, Vec<&OptionPath>>::new();
        let mut pending = Vec::new();
        for (_, write) in &self.writes {
            if self.policies.get(&write.path) != Some(&Some(Policy::DeferredModule)) {
                continue;
            }
            if let Some(module) = &write.module {
                pending.push((&write.path, module));
            }
            if let Some(source) = &write.config_read {
                users.entry(source).or_default().push(&write.path);
            }
        }
        while let Some((option, module)) = pending.pop() {
            if selections
                .entry(option.clone())
                .or_default()
                .insert(module.clone())
                && let Some(dependents) = users.get(option)
            {
                pending.extend(dependents.iter().map(|p| (*p, module)));
            }
        }
        selections
    }

    fn config_for(&self, config: &Type, facts: &Facts, args: Option<&Types>) -> Type {
        fn overlay(base: &mut Type, extra: &Type) {
            if let (Type::Record(fields), Type::Record(other)) = (&mut *base, extra) {
                for (key, value) in other {
                    overlay(fields.entry(key.clone()).or_insert(Type::Dyn), value);
                }
            } else {
                *base = extra.clone();
            }
        }
        let mut result = args
            .and_then(|a| a.get("config"))
            .map_or(Type::Dyn, |ty| crate::check::shape(ty).into_owned());
        overlay(&mut result, config);
        if self.open || self.partial {
            for read in &facts.reads {
                let mut tree = &mut result;
                for key in read {
                    let Type::Record(fields) = tree else { break };
                    tree = fields.entry(key.clone()).or_insert(Type::Dyn);
                }
            }
        }
        result
    }

    fn readable(&self) -> Type {
        fn insert(tree: &mut Type, path: &[String], value: Type) {
            let Some((head, tail)) = path.split_first() else {
                *tree = value;
                return;
            };
            if !matches!(tree, Type::Record(_)) {
                *tree = Type::Record(Types::new());
            }
            let Type::Record(fields) = tree else {
                unreachable!()
            };
            insert(fields.entry(head.clone()).or_insert(Type::Dyn), tail, value);
        }
        let mut result = Type::Record(Types::new());
        for (path, policy) in &self.policies {
            insert(
                &mut result,
                path,
                policy.map_or(Type::Dyn, Policy::read_type),
            );
        }
        for (path, child) in &self.children {
            insert(&mut result, path, child.readable());
        }
        result
    }
}
