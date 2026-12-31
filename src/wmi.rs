//! Il minimo di WMI che serve: query e chiamata di metodi con parametri uint32.
use windows::core::{Result, BSTR, HSTRING, PCWSTR, VARIANT};
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Variant::InitVariantFromBuffer;
use windows::Win32::System::Wmi::*;

pub struct Wmi {
    svc: IWbemServices,
}

impl Wmi {
    pub fn connect(namespace: &str) -> Result<Self> {
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let svc = locator.ConnectServer(&BSTR::from(namespace), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
            // 10 = autenticazione Windows, 0 = nessuna autorizzazione aggiuntiva
            CoSetProxyBlanket(&svc, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
            Ok(Wmi { svc })
        }
    }

    /// Primo risultato di una query WQL.
    pub fn first(&self, query: &str) -> Option<IWbemClassObject> {
        unsafe {
            let e = self
                .svc
                .ExecQuery(&BSTR::from("WQL"), &BSTR::from(query), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)
                .ok()?;
            let mut row = [None];
            let mut n = 0;
            e.Next(5000, &mut row, &mut n).ok().ok()?;
            row[0].take()
        }
    }

    /// Percorso dell'istanza attiva di una classe.
    pub fn instance(&self, class: &str) -> Option<String> {
        let o = self.first(&format!("SELECT * FROM {class}"))?;
        let v = property(&o, "__PATH")?;
        BSTR::try_from(&v).ok().map(|s| s.to_string())
    }

    pub fn call(&self, class: &str, path: &str, method: &str, inputs: &[(&str, u32)], output: Option<&str>) -> Result<Option<u32>> {
        let inputs: Vec<(&str, VARIANT)> = inputs.iter().map(|(n, v)| (*n, VARIANT::from(*v as i32))).collect();
        let result = self.exec(class, path, method, &inputs)?;
        Ok(output.and_then(|name| result.as_ref().and_then(|r| number(r, name))))
    }

    /// Chiamata con parametri di qualunque tipo; restituisce l'oggetto dei risultati.
    pub fn exec(&self, class: &str, path: &str, method: &str, inputs: &[(&str, VARIANT)]) -> Result<Option<IWbemClassObject>> {
        unsafe {
            let mut definition = None;
            self.svc.GetObject(&BSTR::from(class), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut definition), None)?;
            let definition = definition.ok_or_else(windows::core::Error::empty)?;
            let mut signature = None;
            let mut out_signature = None;
            definition.GetMethod(&HSTRING::from(method), 0, &mut signature, &mut out_signature)?;
            let params = match signature {
                Some(s) if !inputs.is_empty() => {
                    let p = s.SpawnInstance(0)?;
                    for (name, value) in inputs {
                        p.Put(&HSTRING::from(*name), 0, value, 0)?;
                    }
                    Some(p)
                }
                _ => None,
            };
            let mut result = None;
            self.svc.ExecMethod(&BSTR::from(path), &BSTR::from(method), WBEM_GENERIC_FLAG_TYPE(0), None, params.as_ref(), Some(&mut result), None)?;
            Ok(result)
        }
    }
}

/// Parametro `uint8[]`.
pub fn bytes(b: &[u8]) -> Result<VARIANT> {
    unsafe { InitVariantFromBuffer(b.as_ptr().cast(), b.len() as u32) }
}

/// Proprietà che contiene un elenco di interi.
pub fn numbers(o: &IWbemClassObject, name: &str) -> Option<Vec<u32>> {
    array(&property(o, name)?)
}
/// Elementi di un SAFEARRAY di interi (uint8, int32 o uint32).
/// `VariantToInt32Array` non converte gli array di byte, quindi si leggono a mano.
fn array(v: &VARIANT) -> Option<Vec<u32>> {
    unsafe {
        let raw = &v.as_raw().Anonymous.Anonymous;
        // 0x2000 = VT_ARRAY; 2/3 = int16/int32, 17/18/19 = uint8/16/32
        if raw.vt & 0x2000 == 0 || !matches!(raw.vt & 0x0FFF, 2 | 3 | 17 | 18 | 19) {
            return None;
        }
        let sa: *const SAFEARRAY = raw.Anonymous.parray.cast();
        let (low, high) = (SafeArrayGetLBound(sa, 1).ok()?, SafeArrayGetUBound(sa, 1).ok()?);
        (low..=high)
            .take(256)
            .map(|i| {
                // l'elemento occupa i byte bassi; il resto resta a zero
                let mut x = 0u32;
                SafeArrayGetElement(sa, &i, (&mut x as *mut u32).cast()).ok().map(|()| x)
            })
            .collect()
    }
}

fn property(o: &IWbemClassObject, name: &str) -> Option<VARIANT> {
    let mut v = VARIANT::default();
    unsafe { o.Get(&HSTRING::from(name), 0, &mut v, None, None) }.ok()?;
    Some(v)
}

/// Proprietà uint32 (WMI la trasporta come intero con segno).
pub fn number(o: &IWbemClassObject, name: &str) -> Option<u32> {
    i32::try_from(&property(o, name)?).ok().map(|v| v as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_arrays_keep_their_values() {
        assert_eq!(array(&bytes(&[1, 0, 44, 100, 255]).unwrap()), Some(vec![1, 0, 44, 100, 255]));
    }

    /// Verifica il passaggio dei parametri su una classe presente in ogni Windows.
    #[test]
    fn method_call_reads_a_registry_value() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let wmi = Wmi::connect("ROOT\\DEFAULT").unwrap();
        // StdRegProv.GetDWORDValue(HKLM, ...): CurrentMajorVersionNumber = 10
        let path = BSTR::from("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        unsafe {
            let mut class = None;
            wmi.svc.GetObject(&BSTR::from("StdRegProv"), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut class), None).unwrap();
            let (mut sig, mut out) = (None, None);
            class.unwrap().GetMethod(&HSTRING::from("GetDWORDValue"), 0, &mut sig, &mut out).unwrap();
            let p = sig.unwrap().SpawnInstance(0).unwrap();
            p.Put(&HSTRING::from("hDefKey"), 0, &VARIANT::from(0x8000_0002u32 as i32), 0).unwrap();
            p.Put(&HSTRING::from("sSubKeyName"), 0, &VARIANT::from(path), 0).unwrap();
            p.Put(&HSTRING::from("sValueName"), 0, &VARIANT::from(BSTR::from("CurrentMajorVersionNumber")), 0).unwrap();
            let mut result = None;
            wmi.svc.ExecMethod(&BSTR::from("StdRegProv"), &BSTR::from("GetDWORDValue"), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&p), Some(&mut result), None).unwrap();
            assert_eq!(number(&result.unwrap(), "uValue"), Some(10));
        }
        // `call`, la strada usata per Lenovo: un uint32 in ingresso (come SetSmartFanMode)...
        let cim = Wmi::connect("ROOT\\CIMV2").unwrap();
        let me = format!("Win32_Process.Handle=\"{}\"", std::process::id());
        let normal = cim.call("Win32_Process", &me, "SetPriority", &[("Priority", 32)], Some("ReturnValue"));
        assert_eq!(normal.unwrap(), Some(0));
        // ... e nessun ingresso con un valore in uscita (come GetSmartFanMode)
        let rights = cim.call("__SystemSecurity", "__SystemSecurity=@", "GetCallerAccessRights", &[], Some("rights"));
        assert!(rights.unwrap().is_some());
    }
}
