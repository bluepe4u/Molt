//! Keep the same generic-password item (and its ACL) across renewals. The
//! comment is a random, non-secret revision, updated atomically with the data.
//! Checking it requests attributes only, never password bytes.
use super::*;
use core_foundation::data::CFData;
use security_framework::{
    item::{
        self, ItemAddOptions, ItemAddValue, ItemClass, ItemSearchOptions, ItemUpdateOptions,
        ItemUpdateValue, Location,
    },
    os::macos::keychain::{SecKeychain, SecPreferencesDomain},
};

const NOT_FOUND: i32 = -25300; // errSecItemNotFound
static ACCESS: Cache = Mutex::new(None);

fn keychain() -> Result<SecKeychain, String> {
    if cfg!(test) {
        return Err(FAILED.into());
    }
    SecKeychain::default_for_domain(SecPreferencesDomain::User).map_err(|_| FAILED.into())
}
fn query(chain: &SecKeychain, name: &str) -> ItemSearchOptions {
    let mut q = ItemSearchOptions::new();
    q.keychains(std::slice::from_ref(chain))
        .class(ItemClass::generic_password())
        .service(SERVICE)
        .account(name);
    q
}
impl Vault for System {
    fn single_item_cache(&self) -> Option<&Cache> {
        Some(&ACCESS)
    }
    fn revision(&self) -> Result<Option<Uuid>, String> {
        let rows = match query(&keychain()?, CURRENT).load_attributes(true).search() {
            Ok(rows) => rows,
            Err(e) if e.code() == NOT_FOUND => return Ok(None),
            Err(_) => return Err(FAILED.into()),
        };
        // kSecAttrComment (icmt). Legacy entries have no revision.
        let attrs = rows.first().and_then(|r| r.simplify_dict()).ok_or(FAILED)?;
        Ok(attrs.get("icmt").and_then(|s| s.parse().ok()))
    }
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        match keychain()?.find_generic_password(SERVICE, name) {
            Ok((value, _)) => Ok(Some(Zeroizing::new(value.to_owned()))),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(_) => Err(FAILED.into()),
        }
    }
    fn put(&self, name: &str, value: &[u8]) -> Result<(), String> {
        let chain = keychain()?;
        let revision = Uuid::new_v4().to_string();
        let data = CFData::from_buffer(value);
        let mut changes = ItemUpdateOptions::new();
        changes
            .set_comment(&revision)
            .set_value(ItemUpdateValue::Data(data.clone()));
        match item::update_item(&query(&chain, name), &changes) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == NOT_FOUND => ItemAddOptions::new(ItemAddValue::Data {
                class: ItemClass::generic_password(),
                data,
            })
            .set_service(SERVICE)
            .set_account_name(name)
            .set_comment(revision)
            .set_location(Location::FileKeychain(chain))
            .add()
            .map_err(|_| FAILED.into()),
            Err(_) => Err(FAILED.into()),
        }
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        match query(&keychain()?, name).delete() {
            Ok(()) => Ok(()),
            Err(e) if e.code() == NOT_FOUND => Ok(()),
            Err(_) => Err(FAILED.into()),
        }
    }
}
