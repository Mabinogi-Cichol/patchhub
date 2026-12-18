local DOWNLOAD_HOSTS = {
    ["extended.hikarifield.co.jp"] = "直接下载",
    ["drive.google.com"] = "Google Drive",
    ["www.dropbox.com"] = "Dropbox",
    ["dropbox.com"] = "Dropbox",
}

local TITLE_LABELS = {
    ["游戏名称"] = true,
    ["遊戲名稱"] = true,
    ["ゲーム名"] = true,
    ["Game Name"] = true,
}

local DATE_LABELS = {
    ["发售日期"] = true,
    ["發售日期"] = true,
    ["発売日"] = true,
    ["Release Date"] = true,
}

local function trim(text)
    if not text then
        return ""
    end
    return (text:gsub("^%s+", ""):gsub("%s+$", ""))
end

local function opt_string(val)
    if type(val) == "string" and val ~= "" then
        return val
    end
    return nil
end

local function has_host(ctx, url, expected_host)
    local ok, parts = pcall(ctx.url_parts, url)
    return ok and parts and parts.host == expected_host
end

local function extract_shop_info(ctx, root)
    local title = ""
    local published_at = nil

    for _, row in ipairs(root:select("table tr")) do
        local th = row:select("th")[1]
        local td = row:select("td")[1]
        if th and td then
            local key = trim(th:text())
            local val = trim(td:text())
            if title == "" and TITLE_LABELS[key] and val ~= "" then
                title = ctx.game_title(val)
            elseif not published_at and DATE_LABELS[key] and val ~= "" then
                published_at = ctx.date(val)
            end
        end
    end

    if title == "" then
        local title_node = root:select("title")[1]
        if title_node then
            local raw = trim(title_node:text())
            raw = raw:gsub("^HIKARI FIELD STORE%s*|%s*", "")
            title = ctx.game_title(raw)
        end
    end

    return title, published_at
end

local function extract_official_title_alias(ctx, root, base_title)
    local aliases = ctx.array()
    local title_node = root:select("title")[1]
    if not title_node then
        return aliases
    end

    local raw = trim(title_node:text())
    local extracted = raw:match("《(.-)》") or raw:match("『(.-)』")
    if not extracted then
        for part in raw:gmatch("[^|]+") do
            local candidate = trim(part)
            if candidate ~= ""
                and not candidate:find("首页", 1, true)
                and not candidate:find("官方中文网站", 1, true)
                and not candidate:find("额外内容", 1, true)
                and not candidate:find("增值内容", 1, true)
            then
                extracted = candidate
                break
            end
        end
    end

    if extracted then
        local cleaned = ctx.game_title(extracted)
        if cleaned ~= "" and cleaned ~= base_title then
            aliases[#aliases + 1] = cleaned
        end
    end
    return aliases
end

local function collect_mirrors(ctx, root, base_url)
    local mirrors = ctx.array()
    local seen = {}

    for _, anchor in ipairs(root:select("a[href]")) do
        local href = trim(anchor:attr("href"))
        if href ~= "" and not href:match("^#") and not href:match("^javascript:") then
            local ok_join, abs_url = pcall(ctx.url_join, base_url, href)
            if ok_join and abs_url and not seen[abs_url] then
                local ok_parts, parts = pcall(ctx.url_parts, abs_url)
                if ok_parts and parts and DOWNLOAD_HOSTS[parts.host] then
                    seen[abs_url] = true
                    local label = trim(anchor:text())
                    if label == "" then
                        label = DOWNLOAD_HOSTS[parts.host]
                    end
                    mirrors[#mirrors + 1] = {
                        url = abs_url,
                        label = label,
                    }
                end
            end
        end
    end

    return mirrors
end

local function find_followup_patch_url(ctx, root, base_url)
    local primary = nil
    local fallback = nil

    for _, anchor in ipairs(root:select("a[href]")) do
        local href = trim(anchor:attr("href"))
        if href ~= "" and not href:match("^#") and not href:match("^javascript:") then
            local ok_join, abs_url = pcall(ctx.url_join, base_url, href)
            if ok_join and abs_url and abs_url ~= base_url and has_host(ctx, abs_url, "hikarifield.co.jp") then
                local lower_href = href:lower()
                local text = trim(anchor:text())
                if lower_href:find("extend", 1, true)
                    or lower_href:find("patch", 1, true)
                    or text:find("额外内容", 1, true)
                    or text:find("增值内容", 1, true)
                then
                    primary = abs_url
                    break
                elseif not fallback and lower_href:find("special", 1, true) then
                    fallback = abs_url
                end
            end
        end
    end

    return primary or fallback
end

local function extract_patch_notes(ctx, root)
    local notes = {}
    local seen = {}
    local published_at = nil

    for _, date_node in ipairs(root:select(".date")) do
        local d = ctx.date(date_node:text())
        if d then
            published_at = d
            break
        end
    end

    for _, p in ipairs(root:select("p")) do
        local text = trim(p:text())
        if text ~= "" and not seen[text] then
            if text:find("增值内容", 1, true)
                or text:find("额外内容", 1, true)
                or text:find("使用方法", 1, true)
                or text:find("适配Steam版", 1, true)
            then
                seen[text] = true
                notes[#notes + 1] = text
                if not published_at then
                    published_at = ctx.date(text)
                end
            end
        end
    end

    local joined = table.concat(notes, "\n")
    return joined ~= "" and joined or nil, published_at
end

local function extract_steam_ids(ctx, root, base_url)
    local links = ctx.array()
    for _, anchor in ipairs(root:select("a[href*='store.steampowered.com']")) do
        local href = trim(anchor:attr("href"))
        if href ~= "" then
            local ok_join, abs_url = pcall(ctx.url_join, base_url, href)
            if ok_join and abs_url then
                links[#links + 1] = abs_url
            end
        end
    end
    return ctx.steam_ids(links)
end

return {
    meta = {
        name = "HIKARI PULSE",
        role = "publisher",
        pages = { "https://store.hikarifield.co.jp/shops" },
        page_hosts = { "store.hikarifield.co.jp", "hikarifield.co.jp" },
        download_hosts = {
            "extended.hikarifield.co.jp",
            "drive.google.com",
            "www.dropbox.com",
            "dropbox.com",
        },
        priority = 100,
        official_title_match = true,
    },

    collect_index = function(ctx, rule, previous)
        local list_url = rule.pages[1]
        ctx.progress("正在获取 HIKARI PULSE 作品列表")

        local validators = nil
        if previous ~= ctx.null and type(previous) == "table" then
            local prev_etag = opt_string(previous.etag)
            local prev_modified = opt_string(previous.modified)
            if prev_etag or prev_modified then
                validators = {
                    etag = prev_etag,
                    modified = prev_modified,
                }
            end
        end

        local response = ctx.get(list_url, validators)
        if response.status == 304 and previous ~= ctx.null and type(previous) == "table" and previous.complete then
            return {
                not_modified = true,
                entries = ctx.array(),
                pending = ctx.array(),
                complete = true,
                etag = opt_string(response.etag) or opt_string(previous.etag),
                modified = opt_string(response.modified) or opt_string(previous.modified),
            }
        end
        if response.status ~= 200 then
            error("source_http_" .. response.status)
        end

        local list_root = ctx.html(response.text)
        local shop_urls = {}
        local seen_shops = {}
        for _, anchor in ipairs(list_root:select(".box.hikari-pulse a.box-link[href]")) do
            local href = trim(anchor:attr("href"))
            if href ~= "" then
                local shop_url = ctx.url_join(response.url, href)
                if not seen_shops[shop_url] and has_host(ctx, shop_url, "store.hikarifield.co.jp") then
                    seen_shops[shop_url] = true
                    shop_urls[#shop_urls + 1] = shop_url
                end
            end
        end

        local entries = ctx.array()
        for idx, shop_url in ipairs(shop_urls) do
            ctx.check_cancel()
            ctx.progress("正在读取 HIKARI PULSE 商品页 (" .. idx .. "/" .. #shop_urls .. ")")
            local shop_res = ctx.get(shop_url)
            if shop_res.status ~= 200 then
                error("shop_http_" .. shop_res.status)
            end

            local shop_root = ctx.html(shop_res.text)
            local title, published_at = extract_shop_info(ctx, shop_root)

            local target_url = nil
            local append_link = shop_root:select(".append-content a[href]")[1]
            if append_link then
                local candidate = ctx.url_join(shop_res.url, trim(append_link:attr("href")))
                if has_host(ctx, candidate, "hikarifield.co.jp") then
                    target_url = candidate
                end
            end

            local official_url = nil
            local hp_link = shop_root:select(".game-hp a[href]")[1]
            if hp_link then
                local candidate = ctx.url_join(shop_res.url, trim(hp_link:attr("href")))
                if has_host(ctx, candidate, "hikarifield.co.jp") then
                    official_url = candidate
                end
            end

            local detail_page = target_url or official_url
            if title ~= "" and detail_page then
                entries[#entries + 1] = {
                    title = title,
                    page = detail_page,
                    current_step = 1,
                    total_steps = 2,
                    step_data = {
                        shop_url = shop_res.url,
                        official_url = official_url,
                        published_at = published_at,
                    },
                    details = ctx.array(),
                }
            end
        end

        return {
            entries = entries,
            pending = ctx.array(),
            complete = true,
            etag = opt_string(response.etag),
            modified = opt_string(response.modified),
        }
    end,

    resolve_detail = function(ctx, rule, state)
        ctx.check_cancel()
        local response = ctx.get(state.page)
        if response.status ~= 200 then
            error("detail_http_" .. response.status)
        end

        local root = ctx.html(response.text)
        local final_url = response.url
        local mirrors = collect_mirrors(ctx, root, final_url)

        if #mirrors == 0 then
            local followup_url = find_followup_patch_url(ctx, root, final_url)
            if followup_url then
                ctx.check_cancel()
                local sub_res = ctx.get(followup_url)
                if sub_res.status ~= 200 then
                    error("detail_followup_http_" .. sub_res.status)
                end
                final_url = sub_res.url
                root = ctx.html(sub_res.text)
                mirrors = collect_mirrors(ctx, root, final_url)
            end
        end

        if #mirrors == 0 then
            error("missing_download_link")
        end

        local notes, page_date = extract_patch_notes(ctx, root)
        local published_at = page_date
        local upstream_page = nil
        if state.step_data ~= ctx.null and type(state.step_data) == "table" then
            if not published_at then
                published_at = opt_string(state.step_data.published_at)
            end
            local shop_url = opt_string(state.step_data.shop_url)
            if shop_url and ctx.navigation_url(shop_url) then
                upstream_page = shop_url
            end
        end

        local aliases = extract_official_title_alias(ctx, root, state.title)
        local steam_ids = extract_steam_ids(ctx, root, final_url)

        local detail = {
            title = state.title,
            page = final_url,
            aliases = aliases,
            steam_ids = steam_ids,
            mirrors = mirrors,
            single_download_group = true,
            text = notes,
            published_at = published_at,
            upstream_page = upstream_page,
        }

        return {
            current_step = state.current_step + 1,
            total_steps = state.total_steps,
            details = { detail },
        }
    end,
}
