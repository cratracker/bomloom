// Adapted from the Apache-2.0 CRA Tracker scanner.
//! Parse as text scalars. Stop before loading aliases or deeply nested collections.
use super::*;
use yaml_rust2::parser::{Event, Parser};
type Reader<'a> = Parser<std::str::Chars<'a>>;
fn next(p: &mut Reader) -> Result<Event> {
    p.next_token()
        .map(|(e, _)| e)
        .map_err(|e| format!("invalid YAML: {e}"))
}
fn value(p: &mut Reader, e: Event, depth: u8, budget: &mut usize) -> Result<Value> {
    if depth > 64 || *budget == 0 {
        return Err("YAML depth or node limit exceeded".into());
    }
    *budget -= 1;
    match e {
        Event::Scalar(s, _, 0, None) => Ok(Value::String(s)),
        Event::MappingStart(0, None) => {
            let mut map = Map::new();
            loop {
                let key = match next(p)? {
                    Event::MappingEnd => break,
                    Event::Scalar(k, _, 0, None) => k,
                    _ => return Err("expected plain YAML mapping keys".into()),
                };
                let e = next(p)?;
                if map.insert(key, value(p, e, depth + 1, budget)?).is_some() {
                    return Err("duplicate YAML key".into());
                }
            }
            Ok(Value::Object(map))
        }
        Event::SequenceStart(0, None) => {
            let mut items = vec![];
            loop {
                let e = next(p)?;
                if e == Event::SequenceEnd {
                    break;
                }
                items.push(value(p, e, depth + 1, budget)?);
            }
            Ok(Value::Array(items))
        }
        _ => Err("unsupported YAML tag, anchor or alias".into()),
    }
}
pub fn documents(text: &str) -> Result<Vec<Value>> {
    let mut p = Parser::new(text.chars());
    let mut docs = vec![];
    let mut budget = 500_000;
    if next(&mut p)? != Event::StreamStart {
        return Err("expected YAML".into());
    }
    while next(&mut p)? == Event::DocumentStart {
        let e = next(&mut p)?;
        docs.push(value(&mut p, e, 0, &mut budget)?);
        if next(&mut p)? != Event::DocumentEnd {
            return Err("invalid YAML document".into());
        }
    }
    Ok(docs)
}
