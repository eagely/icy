use crate::{
    checker::TypedClause,
    diagnostics::{ErrorKind, Result},
    err,
    model::{Lit, Loc, Pat, Type, TypeDef, TypeDefs},
    resolver::Symbols,
};

pub fn check_exhaustiveness(
    definitions: &[TypedClause],
    param_types: &[Type],
    loc: Loc,
    defs: &TypeDefs,
    symbols: &Symbols,
) -> Result<()> {
    let rows: Vec<Vec<Pat>> = definitions
        .iter()
        .map(|c| c.patterns.iter().map(|p| p.node.clone()).collect())
        .collect();

    if let Some(witness) = find_unmatched_matrix(&rows, param_types, defs, symbols) {
        return err!(
            ErrorKind::NonExhaustiveMatch,
            loc,
            format!(
                "Non-exhaustive patterns: missing case for {}",
                witness.join(" ")
            )
        );
    }
    Ok(())
}

fn find_unmatched_matrix(
    rows: &[Vec<Pat>],
    types: &[Type],
    defs: &TypeDefs,
    symbols: &Symbols,
) -> Option<Vec<String>> {
    if types.is_empty() {
        return if rows.is_empty() {
            Some(Vec::new())
        } else {
            None
        };
    }

    if rows.iter().any(|row| row.iter().all(is_irrefutable)) {
        return None;
    }

    let rows = expand_first_column(rows);
    let first_type = types[0].zonk();
    let rest_types = &types[1..];

    if rows.iter().all(|row| is_irrefutable(&row[0])) {
        let default_rows: Vec<Vec<Pat>> = rows.iter().map(|row| row[1..].to_vec()).collect();
        return find_unmatched_matrix(&default_rows, rest_types, defs, symbols).map(
            |mut witness| {
                witness.insert(0, "_".to_string());
                witness
            },
        );
    }

    match Ctor::of(&first_type, defs, symbols) {
        None => {
            let default_rows: Vec<Vec<Pat>> = rows
                .iter()
                .filter(|row| is_irrefutable(&row[0]))
                .map(|row| row[1..].to_vec())
                .collect();

            find_unmatched_matrix(&default_rows, rest_types, defs, symbols).map(|mut witness| {
                witness.insert(0, "_".to_string());
                witness
            })
        }
        Some(ctors) => {
            for ctor in ctors {
                let spec_rows: Vec<Vec<Pat>> = rows
                    .iter()
                    .filter_map(|row| {
                        specialize_row(&row[0], &ctor).map(|mut fields| {
                            fields.extend(row[1..].iter().cloned());
                            fields
                        })
                    })
                    .collect();

                let sub_types: Vec<Type> = ctor
                    .subtypes(&first_type)
                    .into_iter()
                    .chain(rest_types.iter().cloned())
                    .collect();

                if let Some(mut witness) =
                    find_unmatched_matrix(&spec_rows, &sub_types, defs, symbols)
                {
                    let rest_witness = witness.split_off(ctor.arity());
                    let mut result = vec![ctor.render(&witness)];
                    result.extend(rest_witness);
                    return Some(result);
                }
            }
            None
        }
    }
}

fn expand_first_column(rows: &[Vec<Pat>]) -> Vec<Vec<Pat>> {
    let mut out = Vec::new();
    for row in rows {
        match &row[0] {
            Pat::Group { patterns } => {
                for alt in patterns {
                    let mut new_row = row.clone();
                    new_row[0] = alt.node.clone();
                    out.push(new_row);
                }
            }
            _ => out.push(row.clone()),
        }
    }
    out
}

fn specialize_row(pattern: &Pat, ctor: &Ctor) -> Option<Vec<Pat>> {
    match (pattern, ctor) {
        (Pat::Any | Pat::Param(_), _) => Some(vec![Pat::Any; ctor.arity()]),
        (Pat::Lit(Lit::Bool(true)), Ctor::True)
        | (Pat::Lit(Lit::Bool(false)), Ctor::False)
        | (Pat::EmptyList, Ctor::Empty) => Some(Vec::new()),
        (Pat::Cons { x, xs }, Ctor::Cons) => Some(vec![x.node.clone(), xs.node.clone()]),
        (Pat::Ctor { tag, .. }, Ctor::Variant { tag: ctor_tag, .. }) if tag == ctor_tag => {
            Some(Vec::new())
        }
        (Pat::Group { .. }, _) => {
            unreachable!("Group pattern is expanded before specialization")
        }
        _ => None,
    }
}

fn is_irrefutable(pattern: &Pat) -> bool {
    match pattern {
        Pat::Any | Pat::Param(_) => true,
        Pat::Group { patterns } => patterns.iter().any(|p| is_irrefutable(&p.node)),
        _ => false,
    }
}

enum Ctor {
    True,
    False,
    Empty,
    Cons,
    Variant { tag: u32, name: String },
}

impl Ctor {
    const fn arity(&self) -> usize {
        match self {
            Self::True | Self::False | Self::Empty | Self::Variant { .. } => 0,
            Self::Cons => 2,
        }
    }

    fn subtypes(&self, ty: &Type) -> Vec<Type> {
        match self {
            Self::Cons => match ty {
                Type::List { elements } => vec![(**elements).clone(), ty.clone()],
                _ => unreachable!("Cons constructor only applies to list types"),
            },
            _ => Vec::new(),
        }
    }

    fn render(&self, fields: &[String]) -> String {
        match self {
            Self::True => "true".to_string(),
            Self::False => "false".to_string(),
            Self::Empty => "[]".to_string(),
            Self::Cons => format!("{}:{}", fields[0], fields[1]),
            Self::Variant { name, .. } => name.clone(),
        }
    }

    fn of(ty: &Type, defs: &TypeDefs, symbols: &Symbols) -> Option<Vec<Self>> {
        match ty {
            Type::Bool => Some(vec![Self::True, Self::False]),
            Type::List { .. } => Some(vec![Self::Empty, Self::Cons]),
            Type::Named(owner, _) => match defs.get(owner)? {
                TypeDef::Enum { variants, .. } => Some(
                    variants
                        .iter()
                        .enumerate()
                        .map(|(tag, variant)| Self::Variant {
                            tag: tag as u32,
                            name: symbols[*variant].node.clone(),
                        })
                        .collect(),
                ),
                TypeDef::Struct { .. } => None,
            },
            _ => None,
        }
    }
}
