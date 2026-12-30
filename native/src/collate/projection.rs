//! Projection for bound, non-retaining scalar aggregates. The first row
//! always runs through ordinary key binding. Resolve *all* input slots
//! before touching a bucket, so a fallback can never count a row twice.
use super::{Aggregate, Cell, Input, Level, Op};
use crate::{
    flat::layout::{Record, Slots},
    value::{Row, Value},
};
use std::io;

pub(crate) struct Projection {
    names: Vec<String>,
    groups: Vec<usize>,
    arguments: Vec<Option<usize>>,
    values: Vec<Value>,
}

impl Aggregate {
    pub(crate) fn projection(&self) -> Option<Projection> {
        if !self.bound
            || self.plan.originals
            || self.plan.incremental
            || self.plan.subcommand.is_some()
            || !self.record_keys.is_empty()
            || crate::value::is_intermediate()
            || crate::json::is_internal()
        {
            return None;
        }
        let mut names = Vec::new();
        let mut add = |key: &str| {
            if !crate::expr::key(key) || crate::expr::chain_alias(key).is_some() {
                return None;
            }
            Some(names.iter().position(|k| k == key).unwrap_or_else(|| {
                names.push(key.to_owned());
                names.len() - 1
            }))
        };
        let mut groups = Vec::new();
        for level in &self.levels {
            let Level::Key {
                source: Input::Key(k),
                capacity: None,
                cube: false,
                ..
            } = level
            else {
                return None;
            };
            groups.push(add(k)?);
        }
        let mut arguments = Vec::new();
        for f in &self.plan.functions {
            if f.script.is_some() || f.callbacks.is_some() || f.inner.is_some() {
                return None;
            }
            arguments.push(match (&f.op, &f.x) {
                (Op::Count, _) => None,
                (Op::Sum | Op::Min | Op::Max | Op::First | Op::Last, Input::Key(k)) => {
                    Some(add(k)?)
                }
                _ => return None,
            });
        }
        Some(Projection {
            values: Vec::with_capacity(names.len()),
            names,
            groups,
            arguments,
        })
    }

    pub(crate) fn push_record<S: Slots>(
        &mut self,
        projection: &mut Projection,
        record: &Record<'_, S>,
    ) -> io::Result<bool> {
        projection.values.clear();
        for name in &projection.names {
            let Some(value) = record.get(name) else {
                return Ok(false);
            };
            projection.values.push(value);
        }
        let mut bucket = &mut self.root;
        for (level, &i) in self.levels.iter().zip(&projection.groups) {
            let Level::Key { name, .. } = level else {
                unreachable!()
            };
            bucket = bucket.child(&self.plan, name, &projection.values[i], None, false);
        }
        bucket.count += 1;
        if bucket.count == 1 {
            bucket
                .state
                .resize_with(self.plan.functions.len(), Cell::default);
        }
        let empty = Row::new();
        for ((f, state), arg) in self
            .plan
            .functions
            .iter()
            .zip(&mut bucket.state)
            .zip(&projection.arguments)
        {
            if let Some(i) = arg {
                // These operations use only the supplied operand. Use the
                // existing accumulator for numeric context and diagnostics.
                let value = projection.values[*i].clone();
                state.update(f, &empty, bucket.count, 0, [None; 2], Some(value))?;
            }
        }
        Ok(true)
    }
}
