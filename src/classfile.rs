//! A minimal Java class file reader: the class name, its superclass and its public setters
//! (`setXxx` with one parameter), which are the attributes a ZK component accepts in a ZUL file.

pub struct ClassInfo {
    #[allow(dead_code)] // read by the tests; kept with the rest of what a class file says
    pub name: String,
    pub super_name: Option<String>,
    /// (attribute, type label)
    pub setters: Vec<(String, String)>,
}

struct Reader<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.d.get(self.at)?;
        self.at += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        let v = u16::from_be_bytes(self.d.get(self.at..self.at + 2)?.try_into().ok()?);
        self.at += 2;
        Some(v)
    }
    fn u32(&mut self) -> Option<u32> {
        let v = u32::from_be_bytes(self.d.get(self.at..self.at + 4)?.try_into().ok()?);
        self.at += 4;
        Some(v)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.at = self.at.checked_add(n).filter(|a| *a <= self.d.len())?;
        Some(())
    }
}

enum Const {
    Utf8(String),
    Class(u16),
    Other,
}

fn type_label(desc: &str) -> String {
    match desc {
        "Z" => "boolean".into(),
        "I" | "J" | "S" | "B" => "integer".into(),
        "D" | "F" => "decimal".into(),
        "Ljava/lang/String;" => "string".into(),
        "Ljava/lang/Class;" => "class".into(),
        d if d.starts_with('[') => format!("{}[]", type_label(&d[1..])),
        d if d.starts_with('L') => d[1..d.len() - 1].rsplit(['/', '$']).next().unwrap_or("").to_owned(),
        d => d.to_owned(),
    }
}

pub fn parse(bytes: &[u8]) -> Option<ClassInfo> {
    let mut r = Reader { d: bytes, at: 0 };
    if r.u32()? != 0xCAFE_BABE {
        return None;
    }
    r.skip(4)?; // minor, major
    let count = r.u16()? as usize;
    let mut pool: Vec<Const> = Vec::with_capacity(count);
    pool.push(Const::Other);
    while pool.len() < count {
        match r.u8()? {
            1 => {
                let n = r.u16()? as usize;
                let s = String::from_utf8_lossy(r.d.get(r.at..r.at + n)?).into_owned();
                r.skip(n)?;
                pool.push(Const::Utf8(s));
            }
            7 => {
                let i = r.u16()?;
                pool.push(Const::Class(i));
            }
            8 | 16 | 19 | 20 => {
                r.skip(2)?;
                pool.push(Const::Other);
            }
            15 => {
                r.skip(3)?;
                pool.push(Const::Other);
            }
            3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => {
                r.skip(4)?;
                pool.push(Const::Other);
            }
            5 | 6 => {
                r.skip(8)?;
                pool.push(Const::Other);
                pool.push(Const::Other);
            }
            _ => return None,
        }
    }
    let utf8 = |i: u16| match pool.get(i as usize) {
        Some(Const::Utf8(s)) => Some(s.as_str()),
        _ => None,
    };
    let class_name = |i: u16| match pool.get(i as usize) {
        Some(Const::Class(n)) => utf8(*n).map(|s| s.replace('/', ".")),
        _ => None,
    };
    r.skip(2)?; // access flags
    let name = class_name(r.u16()?)?;
    let super_index = r.u16()?;
    let super_name = if super_index == 0 { None } else { class_name(super_index) };
    let interfaces = r.u16()? as usize;
    r.skip(interfaces * 2)?;
    for _ in 0..r.u16()? {
        r.skip(6)?; // field: access, name, descriptor
        for _ in 0..r.u16()? {
            r.skip(2)?;
            let len = r.u32()? as usize;
            r.skip(len)?;
        }
    }
    let mut setters = Vec::new();
    for _ in 0..r.u16()? {
        let (access, n, desc) = (r.u16()?, r.u16()?, r.u16()?);
        for _ in 0..r.u16()? {
            r.skip(2)?;
            let len = r.u32()? as usize;
            r.skip(len)?;
        }
        let (Some(method), Some(desc)) = (utf8(n), utf8(desc)) else { continue };
        let public = access & 0x0001 != 0 && access & 0x0008 == 0;
        let attr = method.strip_prefix("set").filter(|a| a.chars().next().is_some_and(|c| c.is_uppercase()));
        if let (true, Some(attr), Some(param)) = (public, attr, desc.strip_suffix(")V").and_then(|d| d.strip_prefix('('))) {
            // exactly one parameter: a primitive, an array or one object type
            let single = !param.is_empty()
                && match param.trim_start_matches('[').chars().next() {
                    Some('L') => param.matches(';').count() == 1 && param.ends_with(';'),
                    Some(_) => param.trim_start_matches('[').len() == 1,
                    None => false,
                };
            if single {
                let attr = if attr.chars().nth(1).is_some_and(|c| c.is_uppercase()) {
                    attr.to_owned()
                } else {
                    attr[..1].to_lowercase() + &attr[1..]
                };
                setters.push((attr, type_label(param)));
            }
        }
    }
    Some(ClassInfo { name, super_name, setters })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_setters_and_superclass_of_a_real_class() {
        // org.zkoss.zul.Label from the local Maven repository, when there is one
        let jar = std::path::Path::new(&std::env::var("HOME").unwrap_or_default())
            .join(".m2/repository/org/zkoss/zk/zul/10.3.0.1-jakarta/zul-10.3.0.1-jakarta.jar");
        let Ok(bytes) = std::fs::read(jar) else { return };
        let zip = crate::zip::Zip::open(&bytes).unwrap();
        let info = parse(&zip.read("org/zkoss/zul/Label.class").unwrap()).unwrap();
        assert_eq!(info.name, "org.zkoss.zul.Label");
        assert_eq!(info.super_name.as_deref(), Some("org.zkoss.zul.impl.XulElement"));
        assert!(info.setters.contains(&("value".into(), "string".into())), "{:?}", info.setters);
        assert!(info.setters.contains(&("multiline".into(), "boolean".into())));
        assert!(parse(b"nope").is_none());
    }
}
