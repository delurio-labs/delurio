//! The names the code's own are turned into: a table's into an entity's, a foreign key's column into a ref's, an
//! exported schema's into a schema's. What a rule names wrongly the configuration names itself.

/// `words` with each first letter large: `oauth_client` -> `OauthClient`; a name that is camelCase stays so inside
pub fn pascal(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w[..1].to_ascii_uppercase() + &w[1..])
        .collect()
}

pub fn camel(name: &str) -> String {
    let p = pascal(name);
    let first = p.chars().next().map(|c| c.to_ascii_lowercase().to_string()).unwrap_or_default();
    first + p.get(1..).unwrap_or("")
}

/// the first prefix of `strip` the name starts with, left out, unless nothing would be left
pub fn stripped<'a>(name: &'a str, strip: &[String]) -> &'a str {
    strip.iter().find_map(|p| name.strip_prefix(p.as_str()).filter(|rest| !rest.is_empty())).unwrap_or(name)
}

/// The singular of a name's last word, by English's regular endings: `stories` -> `story`, `boxes` -> `box`, `users` ->
/// `user`. A word that only looks plural (`status`, `address`, `analysis`) stays.
pub fn singular(name: &str) -> String {
    let without = |n: usize| name[..name.len() - n].to_string();
    let ends = |list: &[&str]| list.iter().any(|e| name.ends_with(e));
    if ends(&["ies"]) && name.len() > 4 {
        return without(3) + "y";
    }
    if ends(&["sses", "shes", "ches", "xes", "zzes", "tuses", "iases"]) {
        return without(2);
    }
    if ends(&["ss", "us", "is"]) || !ends(&["s"]) || name.len() < 3 {
        return name.to_string();
    }
    without(1)
}

/// an entity's name, from its table's
pub fn entity(table: &str, strip: &[String], one: bool) -> String {
    let name = stripped(table, strip);
    pascal(&if one { singular(name) } else { name.to_string() })
}

/// a ref's name, from the column that holds its key: `oauth_client_id` -> `client` where `oauth_` is left out
pub fn reference(column: &str, strip: &[String]) -> String {
    // a column may be named in camelCase in the database too
    let name = ["_id", "Id"].iter().find_map(|e| column.strip_suffix(e)).filter(|n| !n.is_empty()).unwrap_or(column);
    camel(stripped(name, strip))
}

/// a schema's name, from its export's: `signUpSchema` -> `SignUp`
pub fn schema(export: &str) -> String {
    pascal(export.strip_suffix("Schema").filter(|n| !n.is_empty()).unwrap_or(export))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_names_its_entity() {
        let strip = ["oauth_".to_string()];
        for (table, name) in [
            ("oauth_clients", "Client"),
            ("oauth_consents", "Consent"),
            ("users", "User"),
            ("user_identities", "UserIdentity"),
            ("addresses", "Address"),
            ("mailboxes", "Mailbox"),
            ("status", "Status"),
            ("statuses", "Status"),
            ("aliases", "Alias"),
            ("releases", "Release"),
            ("audit_log", "AuditLog"),
            ("oauth_", "Oauth"),
        ] {
            assert_eq!(entity(table, &strip, true), name, "{table}");
        }
        assert_eq!(entity("users", &[], false), "Users");
    }

    #[test]
    fn a_column_names_its_ref_and_an_export_its_schema() {
        let strip = ["oauth_".to_string()];
        assert_eq!(reference("oauth_client_id", &strip), "client");
        assert_eq!(reference("user_id", &strip), "user");
        assert_eq!(reference("parentId", &[]), "parent");
        assert_eq!(reference("created_by", &[]), "createdBy");
        assert_eq!(reference("id", &[]), "id");
        assert_eq!(schema("authorizeQuerySchema"), "AuthorizeQuery");
        assert_eq!(schema("Schema"), "Schema");
        assert_eq!(schema("maxAge"), "MaxAge");
    }
}
