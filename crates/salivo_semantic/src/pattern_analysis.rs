// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::symbol_table::SymbolTable;
use crate::types::SemanticType;
use salivo_common::span::Span;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Constructor {
    IntRange(i64, i64),
    Float(String),
    Bool(bool),
    CharRange(char, char),
    String(String),
    Tuple(usize),
    Struct(String, Vec<String>), // Name, field names
    Enum(String, String, bool),  // Enum name, variant name, has payload
    Wildcard,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeconstructedPattern {
    pub ctor: Constructor,
    pub fields: Vec<DeconstructedPattern>,
    pub span: Span,
}

impl DeconstructedPattern {
    pub fn wildcard(span: Span) -> Self {
        Self {
            ctor: Constructor::Wildcard,
            fields: vec![],
            span,
        }
    }

    pub fn from_ast(ast_pat: &salivo_frontend::ast::Pattern) -> Vec<Self> {
        use salivo_frontend::ast::Pattern;
        match ast_pat {
            Pattern::Wildcard(span) => vec![Self::wildcard(*span)],
            Pattern::Identifier(id) => vec![Self::wildcard(id.span)],
            Pattern::Literal(lit) => {
                let ctor = match lit {
                    salivo_frontend::ast::Literal::Integer(v, _) => Constructor::IntRange(*v, *v),
                    salivo_frontend::ast::Literal::Float(v, _) => Constructor::Float(v.to_string()),
                    salivo_frontend::ast::Literal::Boolean(v, _) => Constructor::Bool(*v),
                    salivo_frontend::ast::Literal::Character(v, _) => {
                        Constructor::CharRange(*v, *v)
                    }
                    salivo_frontend::ast::Literal::String(v, _) => {
                        Constructor::String(v.to_string())
                    }
                };
                vec![Self {
                    ctor,
                    fields: vec![],
                    span: lit.span(),
                }]
            }
            Pattern::Range(r) => {
                let start_ctor = Self::from_ast(&r.start)[0].ctor.clone();
                let end_ctor = Self::from_ast(&r.end)[0].ctor.clone();
                let ctor = match (start_ctor, end_ctor) {
                    (Constructor::IntRange(s, _), Constructor::IntRange(e, _)) => {
                        let actual_end = if r.inclusive { e } else { e - 1 };
                        Constructor::IntRange(s, actual_end)
                    }
                    (Constructor::CharRange(s, _), Constructor::CharRange(e, _)) => {
                        let actual_end = if r.inclusive {
                            e
                        } else {
                            std::char::from_u32(e as u32 - 1).unwrap_or(e)
                        };
                        Constructor::CharRange(s, actual_end)
                    }
                    _ => Constructor::Wildcard,
                };
                vec![Self {
                    ctor,
                    fields: vec![],
                    span: r.span,
                }]
            }
            Pattern::Tuple(tup) => {
                // Cartesian product of all elements
                let mut results = vec![vec![]];
                for elem in &tup.elements {
                    let elem_pats = Self::from_ast(elem);
                    let mut new_results = Vec::new();
                    for res in &results {
                        for ep in &elem_pats {
                            let mut new_res = res.clone();
                            new_res.push(ep.clone());
                            new_results.push(new_res);
                        }
                    }
                    results = new_results;
                }

                results
                    .into_iter()
                    .map(|fields| Self {
                        ctor: Constructor::Tuple(tup.elements.len()),
                        fields,
                        span: tup.span,
                    })
                    .collect()
            }
            Pattern::Struct(str_pat) => {
                let mut sorted_fields: Vec<_> = str_pat.fields.iter().collect();
                sorted_fields.sort_by_key(|f| &f.field_name);
                let field_names = sorted_fields
                    .iter()
                    .map(|f| f.field_name.to_string())
                    .collect::<Vec<_>>();

                let mut results = vec![vec![]];
                for f in sorted_fields {
                    let elem_pats = if let Some(p) = &f.pattern {
                        Self::from_ast(p)
                    } else {
                        vec![Self::wildcard(f.span)]
                    };
                    let mut new_results = Vec::new();
                    for res in &results {
                        for ep in &elem_pats {
                            let mut new_res = res.clone();
                            new_res.push(ep.clone());
                            new_results.push(new_res);
                        }
                    }
                    results = new_results;
                }

                results
                    .into_iter()
                    .map(|fields| Self {
                        ctor: Constructor::Struct(
                            str_pat.struct_name.to_string(),
                            field_names.clone(),
                        ),
                        fields,
                        span: str_pat.span,
                    })
                    .collect()
            }
            Pattern::Enum(enum_pat) => {
                let has_payload = enum_pat.payload.is_some();
                let enum_name = enum_pat.enum_name.unwrap_or("").to_string();
                let variant_name = enum_pat.variant_name.to_string();

                if let Some(ref p) = enum_pat.payload {
                    if let Pattern::Struct(str_pat) = &**p {
                        let mut sorted_fields = str_pat.fields.clone();
                        sorted_fields.sort_by(|a, b| a.field_name.cmp(b.field_name));

                        let mut results = vec![vec![]];
                        for f in sorted_fields {
                            let elem_pats = if let Some(ip) = f.pattern {
                                Self::from_ast(&ip)
                            } else {
                                vec![Self::wildcard(f.span)]
                            };
                            let mut new_results = Vec::new();
                            for res in &results {
                                for ep in &elem_pats {
                                    let mut new_res = res.clone();
                                    new_res.push(ep.clone());
                                    new_results.push(new_res);
                                }
                            }
                            results = new_results;
                        }

                        results
                            .into_iter()
                            .map(|inner_fields| {
                                let payload_pat = Self {
                                    ctor: Constructor::Tuple(inner_fields.len()),
                                    fields: inner_fields,
                                    span: str_pat.span,
                                };
                                Self {
                                    ctor: Constructor::Enum(
                                        enum_name.clone(),
                                        variant_name.clone(),
                                        has_payload,
                                    ),
                                    fields: vec![payload_pat],
                                    span: enum_pat.span,
                                }
                            })
                            .collect()
                    } else {
                        let payload_pats = Self::from_ast(p);
                        payload_pats
                            .into_iter()
                            .map(|payload_pat| Self {
                                ctor: Constructor::Enum(
                                    enum_name.clone(),
                                    variant_name.clone(),
                                    has_payload,
                                ),
                                fields: vec![payload_pat],
                                span: enum_pat.span,
                            })
                            .collect()
                    }
                } else {
                    vec![Self {
                        ctor: Constructor::Enum(enum_name, variant_name, has_payload),
                        fields: vec![],
                        span: enum_pat.span,
                    }]
                }
            }
            Pattern::Or(pats, _) => pats.iter().flat_map(|p| Self::from_ast(p)).collect(),
        }
    }
}

pub struct Matrix {
    pub rows: Vec<Vec<DeconstructedPattern>>,
}

impl Matrix {
    pub fn new(rows: Vec<Vec<DeconstructedPattern>>) -> Self {
        Self { rows }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

pub struct PatternAnalysisError {
    pub message: String,
    pub span: Span,
}

pub struct PatternAnalyzer {}

impl Default for PatternAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl PatternAnalyzer {
    pub fn new() -> Self {
        Self {}
    }

    pub fn is_useful(
        &self,
        matrix: &Matrix,
        row: &[DeconstructedPattern],
        expected_types: &[SemanticType],
        sym: &SymbolTable,
    ) -> bool {
        if matrix.is_empty() {
            return true;
        }
        if row.is_empty() {
            return false;
        }

        let ctor = &row[0].ctor;
        let head_ty = &expected_types[0];

        match ctor {
            Constructor::Wildcard => {
                let mut ctors = HashSet::new();
                for r in &matrix.rows {
                    if !r.is_empty() && r[0].ctor != Constructor::Wildcard {
                        ctors.insert(r[0].ctor.clone());
                    }
                }

                let is_complete = self.is_complete_signature(&ctors, head_ty, sym);

                if is_complete {
                    let all_ctors = self.get_complete_constructors(&ctors, head_ty, sym);
                    for c in all_ctors {
                        let spec_matrix = self.specialize_matrix(matrix, &c);
                        let mut new_row =
                            vec![DeconstructedPattern::wildcard(row[0].span); self.arity(&c)];
                        new_row.extend_from_slice(&row[1..]);
                        let new_types = self.specialize_types(&c, expected_types, sym);
                        if self.is_useful(&spec_matrix, &new_row, &new_types, sym) {
                            return true;
                        }
                    }
                    false
                } else {
                    let default_matrix = self.default_matrix(matrix);
                    self.is_useful(&default_matrix, &row[1..], &expected_types[1..], sym)
                }
            }
            _ => {
                let spec_matrix = self.specialize_matrix(matrix, ctor);
                let mut new_row = row[0].fields.clone();
                new_row.extend_from_slice(&row[1..]);
                let new_types = self.specialize_types(ctor, expected_types, sym);
                self.is_useful(&spec_matrix, &new_row, &new_types, sym)
            }
        }
    }

    pub fn compute_missing(
        &self,
        matrix: &Matrix,
        expected_types: &[SemanticType],
        sym: &SymbolTable,
    ) -> Vec<Vec<DeconstructedPattern>> {
        if matrix.is_empty() {
            let mut row = Vec::new();
            for _ in expected_types {
                row.push(DeconstructedPattern::wildcard(Span::default()));
            }
            return vec![row];
        }
        if expected_types.is_empty() {
            return vec![];
        }

        let head_ty = &expected_types[0];
        let mut ctors = HashSet::new();
        for r in &matrix.rows {
            if !r.is_empty() {
                if r[0].ctor == Constructor::Wildcard {
                    return vec![];
                }
                ctors.insert(r[0].ctor.clone());
            }
        }

        let mut missing = Vec::new();

        if self.is_complete_signature(&ctors, head_ty, sym) {
            let all_ctors = self.get_complete_constructors(&ctors, head_ty, sym);
            for c in all_ctors {
                let spec_matrix = self.specialize_matrix(matrix, &c);
                let new_types = self.specialize_types(&c, expected_types, sym);
                let mc = self.compute_missing(&spec_matrix, &new_types, sym);

                let arity = self.arity(&c);
                for mut mc_row in mc {
                    let fields = mc_row.drain(0..arity).collect();
                    let mut new_row = vec![DeconstructedPattern {
                        ctor: c.clone(),
                        fields,
                        span: Span::default(),
                    }];
                    new_row.extend(mc_row);
                    missing.push(new_row);
                }
            }
        } else {
            let default_matrix = self.default_matrix(matrix);
            let md = self.compute_missing(&default_matrix, &expected_types[1..], sym);

            if !md.is_empty() {
                let all_ctors = self.get_complete_constructors(&ctors, head_ty, sym);
                if !all_ctors.is_empty()
                    && (matches!(
                        head_ty,
                        SemanticType::Bool
                            | SemanticType::Enum(_)
                            | SemanticType::Int
                            | SemanticType::Long
                            | SemanticType::Short
                            | SemanticType::Byte
                            | SemanticType::Char
                    ))
                {
                    for c in all_ctors {
                        if !self.ctor_is_covered(&c, &ctors) {
                            let arity = self.arity(&c);
                            for md_row in &md {
                                let mut fields = Vec::new();
                                for _ in 0..arity {
                                    fields.push(DeconstructedPattern::wildcard(Span::default()));
                                }
                                let mut new_row = vec![DeconstructedPattern {
                                    ctor: c.clone(),
                                    fields,
                                    span: Span::default(),
                                }];
                                new_row.extend(md_row.clone());
                                missing.push(new_row);
                            }
                        }
                    }
                } else {
                    for md_row in md {
                        let mut new_row = vec![DeconstructedPattern::wildcard(Span::default())];
                        new_row.extend(md_row);
                        missing.push(new_row);
                    }
                }
            }
        }

        missing
    }

    fn ctor_is_covered(&self, test_ctor: &Constructor, ctors: &HashSet<Constructor>) -> bool {
        for pat_ctor in ctors {
            if self.constructor_matches(pat_ctor, test_ctor) {
                return true;
            }
        }
        false
    }

    fn constructor_matches(&self, pat_ctor: &Constructor, test_ctor: &Constructor) -> bool {
        match (pat_ctor, test_ctor) {
            (Constructor::IntRange(ps, pe), Constructor::IntRange(ts, te)) => {
                *ts >= *ps && *te <= *pe
            }
            (Constructor::CharRange(ps, pe), Constructor::CharRange(ts, te)) => {
                *ts >= *ps && *te <= *pe
            }
            (Constructor::Enum(e1, v1, p1), Constructor::Enum(e2, v2, p2)) => {
                let e1_short = e1.rsplit('.').next().unwrap_or(e1);
                let e2_short = e2.rsplit('.').next().unwrap_or(e2);
                (e1_short == e2_short || e1.is_empty() || e2.is_empty()) && v1 == v2 && p1 == p2
            }
            (a, b) => a == b,
        }
    }

    fn specialize_matrix(&self, matrix: &Matrix, ctor: &Constructor) -> Matrix {
        let mut new_rows = Vec::new();
        for row in &matrix.rows {
            if row.is_empty() {
                continue;
            }
            let first = &row[0];
            if self.constructor_matches(&first.ctor, ctor) {
                let mut new_row = first.fields.clone();
                new_row.extend_from_slice(&row[1..]);
                new_rows.push(new_row);
            } else if first.ctor == Constructor::Wildcard {
                let mut new_row =
                    vec![DeconstructedPattern::wildcard(first.span); self.arity(ctor)];
                new_row.extend_from_slice(&row[1..]);
                new_rows.push(new_row);
            }
        }
        Matrix::new(new_rows)
    }

    fn default_matrix(&self, matrix: &Matrix) -> Matrix {
        let mut new_rows = Vec::new();
        for row in &matrix.rows {
            if row.is_empty() {
                continue;
            }
            let first = &row[0];
            if first.ctor == Constructor::Wildcard {
                new_rows.push(row[1..].to_vec());
            }
        }
        Matrix::new(new_rows)
    }

    fn arity(&self, ctor: &Constructor) -> usize {
        match ctor {
            Constructor::Tuple(n) => *n,
            Constructor::Struct(_, fields) => fields.len(),
            Constructor::Enum(_, _, has_payload) if *has_payload => 1,
            _ => 0,
        }
    }

    fn specialize_types(
        &self,
        ctor: &Constructor,
        expected_types: &[SemanticType],
        sym: &SymbolTable,
    ) -> Vec<SemanticType> {
        let mut res = Vec::new();
        if expected_types.is_empty() {
            return res;
        }
        let head = &expected_types[0];

        match ctor {
            Constructor::Tuple(_) => {
                if let SemanticType::Tuple(elements) = head {
                    res.extend(elements.clone());
                }
            }
            Constructor::Struct(name, _) => {
                if let Some(crate::symbol_table::Symbol::Struct { fields, .. }) = sym.lookup(name) {
                    let mut field_names: Vec<_> = fields.keys().collect();
                    field_names.sort();
                    for f_name in field_names {
                        res.push(fields.get(f_name).cloned().unwrap_or(SemanticType::Unknown));
                    }
                } else {
                    for _ in 0..self.arity(ctor) {
                        res.push(SemanticType::Unknown);
                    }
                }
            }
            Constructor::Enum(enum_name, variant, has_payload) if *has_payload => {
                if let Some(crate::symbol_table::Symbol::Enum { variants, .. }) =
                    sym.lookup(enum_name)
                {
                    if let Some(variant_kind) = variants.get(variant) {
                        let payload_ty = match variant_kind {
                            crate::symbol_table::EnumVariantKind::Unit => SemanticType::Unknown,
                            crate::symbol_table::EnumVariantKind::Tuple(tys) => {
                                if tys.len() == 1 {
                                    tys[0].clone()
                                } else {
                                    SemanticType::Tuple(tys.clone())
                                }
                            }
                            crate::symbol_table::EnumVariantKind::Struct(fields) => {
                                let mut sorted_keys: Vec<_> = fields.keys().cloned().collect();
                                sorted_keys.sort();
                                let tys = sorted_keys
                                    .into_iter()
                                    .map(|k| fields[&k].clone())
                                    .collect();
                                SemanticType::Tuple(tys)
                            }
                        };
                        res.push(payload_ty);
                    } else {
                        res.push(SemanticType::Unknown);
                    }
                } else {
                    res.push(SemanticType::Unknown);
                }
            }
            _ => {}
        }

        res.extend_from_slice(&expected_types[1..]);
        res
    }

    fn is_complete_signature(
        &self,
        ctors: &HashSet<Constructor>,
        ty: &SemanticType,
        sym: &SymbolTable,
    ) -> bool {
        if matches!(
            ty,
            SemanticType::Int
                | SemanticType::Long
                | SemanticType::Short
                | SemanticType::Byte
                | SemanticType::Char
        ) {
            return true;
        }
        let all_ctors = self.get_complete_constructors(ctors, ty, sym);
        if all_ctors.is_empty() {
            return false;
        }

        for c in &all_ctors {
            if !self.ctor_is_covered(c, ctors) {
                return false;
            }
        }
        true
    }

    fn get_complete_constructors(
        &self,
        ctors: &HashSet<Constructor>,
        ty: &SemanticType,
        sym: &SymbolTable,
    ) -> Vec<Constructor> {
        match ty {
            SemanticType::Int | SemanticType::Long | SemanticType::Short | SemanticType::Byte => {
                let (min_val, max_val) = match ty {
                    SemanticType::Int => (i32::MIN as i64, i32::MAX as i64),
                    SemanticType::Long => (i64::MIN, i64::MAX),
                    SemanticType::Short => (i16::MIN as i64, i16::MAX as i64),
                    SemanticType::Byte => (0, 255),
                    _ => unreachable!(),
                };
                let mut boundaries: Vec<i128> = vec![min_val as i128, (max_val as i128) + 1];
                for c in ctors {
                    if let Constructor::IntRange(s, e) = c {
                        boundaries.push(*s as i128);
                        boundaries.push((*e as i128) + 1);
                    }
                }
                boundaries.sort();
                boundaries.dedup();

                let mut res = Vec::new();
                for i in 0..boundaries.len() - 1 {
                    let s = boundaries[i];
                    let e = boundaries[i + 1] - 1;
                    if s <= e && s >= (min_val as i128) && e <= (max_val as i128) {
                        res.push(Constructor::IntRange(s as i64, e as i64));
                    }
                }
                res
            }
            SemanticType::Char => {
                let min_val: u32 = 0;
                let max_val: u32 = 0x10FFFF;
                let mut boundaries: Vec<u32> = vec![min_val, max_val + 1];
                for c in ctors {
                    if let Constructor::CharRange(s, e) = c {
                        boundaries.push(*s as u32);
                        boundaries.push((*e as u32) + 1);
                    }
                }
                boundaries.sort();
                boundaries.dedup();

                let mut res = Vec::new();
                for i in 0..boundaries.len() - 1 {
                    let s = boundaries[i];
                    let e = boundaries[i + 1] - 1;
                    if s <= e && s >= min_val && e <= max_val {
                        res.push(Constructor::CharRange(
                            std::char::from_u32(s).unwrap_or('\0'),
                            std::char::from_u32(e).unwrap_or('\0'),
                        ));
                    }
                }
                res
            }
            SemanticType::Bool => vec![Constructor::Bool(true), Constructor::Bool(false)],
            SemanticType::Tuple(elements) => vec![Constructor::Tuple(elements.len())],
            // std Option/Result are structs but matched as {Some, None} / {Ok, Err}.
            SemanticType::Struct(name)
            | SemanticType::GenericInstance {
                base_name: name, ..
            } if matches!(
                name.as_str(),
                "salivo.std.core.Option" | "salivo.std.core.Result"
            ) =>
            {
                let variants: [(&str, bool); 2] = if name.ends_with("Option") {
                    [("Some", true), ("None", false)]
                } else {
                    [("Ok", true), ("Err", true)]
                };
                variants
                    .iter()
                    .map(|(v, p)| Constructor::Enum(name.clone(), v.to_string(), *p))
                    .collect()
            }
            SemanticType::Struct(name) => {
                if let Some(crate::symbol_table::Symbol::Struct { fields, .. }) = sym.lookup(name) {
                    let mut field_names: Vec<String> = fields.keys().cloned().collect();
                    field_names.sort();
                    vec![Constructor::Struct(name.clone(), field_names)]
                } else {
                    vec![]
                }
            }
            SemanticType::GenericInstance {
                base_name: name, ..
            }
            | SemanticType::Enum(name) => {
                let symbol = sym.lookup(name).or_else(|| {
                    let short_name = name.rsplit('.').next().unwrap_or(name);
                    sym.lookup(short_name)
                });
                if let Some(crate::symbol_table::Symbol::Enum { variants, .. }) = symbol {
                    let mut res = Vec::new();
                    for (v_name, payload) in variants {
                        let has_payload =
                            !matches!(payload, crate::symbol_table::EnumVariantKind::Unit);
                        res.push(Constructor::Enum(name.clone(), v_name.clone(), has_payload));
                    }
                    res
                } else {
                    vec![]
                }
            }
            _ => vec![],
        }
    }
}

impl std::fmt::Display for DeconstructedPattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.ctor {
            Constructor::Wildcard => write!(f, "_"),
            Constructor::IntRange(s, e) => {
                if s == e {
                    write!(f, "{}", s)
                } else {
                    write!(f, "{}..={}", s, e)
                }
            }
            Constructor::Float(v) => write!(f, "{}", v),
            Constructor::Bool(v) => write!(f, "{}", v),
            Constructor::CharRange(s, e) => {
                if s == e {
                    write!(f, "'{}'", s)
                } else {
                    write!(f, "'{}'..='{}'", s, e)
                }
            }
            Constructor::String(v) => write!(f, "\"{}\"", v),
            Constructor::Tuple(_) => {
                write!(f, "(")?;
                for (i, p) in self.fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", p)?;
                }
                write!(f, ")")
            }
            Constructor::Struct(name, field_names) => {
                write!(f, "{} {{ ", name)?;
                for (i, p) in self.fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    let fname = field_names.get(i).map(|s| s.as_str()).unwrap_or("?");
                    write!(f, "{}: {}", fname, p)?;
                }
                write!(f, " }}")
            }
            Constructor::Enum(name, variant, has_payload) => {
                if name.is_empty() {
                    write!(f, "{}", variant)?;
                } else {
                    write!(f, "{}::{}", name, variant)?;
                }
                if *has_payload && !self.fields.is_empty() {
                    write!(f, "({})", self.fields[0])?;
                }
                Ok(())
            }
        }
    }
}
