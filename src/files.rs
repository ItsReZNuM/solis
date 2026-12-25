//! Dosya araması. Windows'un kendi arama dizinine sorulur, disk taranmaz.
//! Dizinin tek kapısı OLE DB; en kısa yolu Windows'la gelen ADO nesneleri.

use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, GUID, HSTRING, PCWSTR, Result};

#[derive(Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub path: String,
}

/// Bekletir; COM'u kurulu, arayüzden ayrı bir iş parçacığından çağrılmalı.
pub fn find(query: &str, limit: usize) -> Result<Vec<Found>> {
    let Some(home) = std::env::home_dir() else { return Ok(Vec::new()) };
    let Some(sql) = sql(query, &home.to_string_lossy(), limit) else { return Ok(Vec::new()) };
    unsafe {
        let class = CLSIDFromProgID(&HSTRING::from("ADODB.Connection"))?;
        let connection: IDispatch = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
        call(&connection, "Open", &["Provider=Search.CollatorDSO;Extended Properties='Application=Windows';".into()])?;
        let rows = IDispatch::try_from(&call(&connection, "Execute", &[sql.as_str().into()])?)?;
        // Hiç satır yokken GetString hata verir.
        let empty = bool::try_from(&call(&rows, "EOF", &[])?)?;
        let text = if empty {
            String::new()
        } else {
            let adclipstring = VARIANT::from(2i32);
            let count = VARIANT::from(limit as i32);
            let text = BSTR::try_from(&call(&rows, "GetString", &[adclipstring, count, "\t".into(), "\n".into()])?)?;
            String::from_utf16_lossy(&text)
        };
        let _ = call(&connection, "Close", &[]);
        Ok(parse(&text))
    }
}

fn sql(query: &str, home: &str, limit: usize) -> Option<String> {
    // LIKE'ın özel harfleri ve tırnak dışarıda kalır, sorgu bozulamaz.
    let query: String = query.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '.' | '(' | ')')).collect();
    let query = query.trim();
    if query.chars().count() < 2 {
        return None;
    }
    let home = home.replace('\\', "/").replace('\'', "''");
    Some(format!(
        "SELECT TOP {limit} System.ItemNameDisplay, System.ItemPathDisplay FROM SystemIndex \
         WHERE SCOPE='file:{home}' AND System.FileName LIKE '%{query}%' \
         AND NOT System.ItemPathDisplay LIKE '%\\AppData\\%' \
         ORDER BY System.DateModified DESC"
    ))
}

fn parse(text: &str) -> Vec<Found> {
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(name, path)| Found { name: name.into(), path: path.trim().into() })
        .collect()
}

/// Yöntem çağırır veya özellik okur.
unsafe fn call(object: &IDispatch, name: &str, args: &[VARIANT]) -> Result<VARIANT> {
    unsafe {
        let name = HSTRING::from(name);
        let mut id = 0;
        object.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(name.as_ptr()), 1, 0, &mut id)?;
        // COM bağımsız değişkenleri sondan başa ister.
        let mut args: Vec<VARIANT> = args.iter().rev().cloned().collect();
        let params = DISPPARAMS { rgvarg: args.as_mut_ptr(), cArgs: args.len() as u32, ..Default::default() };
        let mut result = VARIANT::default();
        object.Invoke(id, &GUID::zeroed(), 0, DISPATCH_METHOD | DISPATCH_PROPERTYGET, &params, Some(&mut result), None, None)?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_cannot_break_out_of_the_text() {
        let sql = sql("rapor' OR '1'='1 %_[", "C:\\Users\\a'b", 5).unwrap();
        assert!(sql.contains("LIKE '%rapor OR 11%'"), "{sql}");
        assert!(sql.contains("file:C:/Users/a''b'"));
        assert_eq!(super::sql("%'", "C:\\", 5), None);
    }

    #[test]
    fn rows_are_split_into_name_and_path() {
        let found = parse("a b.txt\tC:\\x\\a b.txt\nc.pdf\tC:\\c.pdf\n");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], Found { name: "a b.txt".into(), path: "C:\\x\\a b.txt".into() });
    }

    /// Bu bilgisayarın dizinine gerçekten sorar.
    #[test]
    fn index_answers() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        assert!(find("solis", 3).unwrap().len() <= 3);
    }
}
