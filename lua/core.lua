-- Regras de negócio do MisTers Radio Bot.
-- O núcleo Rust fornece IDs como strings para evitar perda de precisão numérica.

function can_control(is_administrator, member_roles, allowed_roles)
    if is_administrator then
        return true
    end

    local allowed = {}
    for _, role_id in ipairs(allowed_roles) do
        allowed[role_id] = true
    end

    for _, role_id in ipairs(member_roles) do
        if allowed[role_id] then
            return true
        end
    end

    return false
end

function valid_radio_name(name)
    return type(name) == "string" and #name > 0 and #name <= 80
end
