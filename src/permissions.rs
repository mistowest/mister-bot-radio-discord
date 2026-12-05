use anyhow::{Context, Result};
use mlua::{Lua, Table};

pub struct RuleEngine {
    lua: Lua,
}

impl RuleEngine {
    pub fn load(path: &str) -> Result<Self> {
        let lua = Lua::new();
        let source = std::fs::read_to_string(path)
            .with_context(|| format!("Não foi possível ler as regras Lua em {path}"))?;
        lua.load(&source).set_name(path).exec()
            .context("Falha ao carregar regras Lua")?;
        Ok(Self { lua })
    }

    pub fn can_control(&self, is_administrator: bool, member_roles: &[u64], allowed_roles: &[u64]) -> Result<bool> {
        let globals = self.lua.globals();
        let authorize: mlua::Function = globals.get("can_control")?;
        let roles = self.lua.create_table()?;
        for (index, role_id) in member_roles.iter().enumerate() {
            roles.set(index + 1, role_id.to_string())?;
        }
        let allowed = self.lua.create_table()?;
        for (index, role_id) in allowed_roles.iter().enumerate() {
            allowed.set(index + 1, role_id.to_string())?;
        }
        authorize.call::<bool>((is_administrator, roles, allowed))
            .context("A função Lua can_control falhou")
    }
}
