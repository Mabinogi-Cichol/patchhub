local BROWSER_VERIFICATION = "source_browser_verification_required"
local AGE_VERIFICATION = "source_age_verification_required"
-- The page keeps an inert copy of the dialog in a template; only a rendered overlay covers the page.
local AGE_GATE = "body > .age-gate__wrapper"
local AGE_CONFIRM = "form.age-gate__form button.age-gate__submit--yes"

local function verification(ctx, page)
    local text = page:lower()
    if text:find("verify you are human by completing the action below", 1, true)
        or text:find("请完成以下操作以验证您是真人", 1, true) then
        return BROWSER_VERIFICATION, false
    end
    if text:find("<title>just a moment", 1, true)
        or text:find("<title>请稍候", 1, true)
        or text:find("performing security verification", 1, true)
        or text:find("verifying you are human. this may take a few seconds", 1, true)
        or text:find("正在进行安全验证", 1, true) then
        return BROWSER_VERIFICATION, true
    end
    if #ctx.html(page):select(AGE_GATE) > 0 then
        return AGE_VERIFICATION, false
    end
end

-- Shared text/DOM helpers. No site routing or host permissions live here.
local function library(ctx, rule)
    local u = {}
    local browser = false
    function u.walk(node)
        local nodes = {node}
        for _, child in ipairs(node:select("*")) do nodes[#nodes + 1] = child end
        return nodes
    end
    function u.first(node, predicate)
        for _, child in ipairs(u.walk(node)) do if predicate(child) then return child end end
    end
    function u.has(node, class)
        for token in (node:attr("class") or ""):gmatch("%S+") do
            if token == class then return true end
        end
        return false
    end
    function u.ancestor(node, predicate)
        local parent = node:parent()
        while parent do
            if predicate(parent) then return parent end
            parent = parent:parent()
        end
    end
    function u.url(base, href)
        local ok, value = pcall(ctx.url_join, base, href)
        if ok and ctx.navigation_url(value) then return value end
    end
    function u.internal(url)
        local host = ctx.url_parts(url).host
        for _, allowed in ipairs(rule.page_hosts) do if host == allowed then return true end end
        return false
    end
    function u.links(node, page, predicate)
        local links, seen = ctx.array(), {}
        for _, anchor in ipairs(node:select("a[href]")) do
            local url = u.url(page, anchor:attr("href"))
            local label = anchor:text()
            if url and not seen[url] and (not predicate or predicate(label, url)) then
                links[#links + 1] = {label = label, url = url}; seen[url] = true
            end
        end
        return links
    end
    function u.link_urls(node)
        local links = ctx.array()
        for _, child in ipairs(u.walk(node)) do
            local value
            if child:tag() == "a" then value = child:attr("href")
            elseif child:tag() == "iframe" then value = child:attr("src") end
            if value then links[#links + 1] = value end
        end
        return links
    end
    function u.texts(node)
        local texts = ctx.array()
        for _, child in ipairs(u.walk(node)) do texts[#texts + 1] = child:text() end
        return texts
    end
    function u.mirrors(node, page)
        return u.links(node, page, function(label)
            local lower = label:lower()
            local mirror = false
            local from = 1
            while true do
                local start, finish = lower:find("mirror%s*%d", from)
                if not start then break end
                local before = start > 1 and utf8.offset(label, -1, start) or start
                if ctx.word_contains(label:sub(before, start - 1) .. "mirror", "mirror") then mirror = true; break end
                from = finish + 1
            end
            local positive = mirror
                or label:find("下载", 1, true) or label:find("下載", 1, true)
                or label:find("载点", 1, true) or label:find("載点", 1, true)
                or label:find("载點", 1, true) or label:find("載點", 1, true)
                or lower:find("download", 1, true)
            return positive and not (label:find("安装说明", 1, true)
                or label:find("安裝說明", 1, true) or lower:find("instructions", 1, true))
        end)
    end
    function u.fetch(url, validators)
        local response = browser and ctx.browser_get(url) or ctx.get(url, validators)
        local reason, waiting = verification(ctx, response.text)
        if not browser and ctx.browser_available and (reason or response.status == 403) then
            browser = true
            response = ctx.browser_get(url)
            reason, waiting = verification(ctx, response.text)
        end
        local age_submitted = false
        while browser and reason do
            if reason == AGE_VERIFICATION then
                local root = ctx.html(response.text)
                if #root:select(AGE_CONFIRM) == 0 then break end
                for _, errors in ipairs(root:select(".age-gate__errors")) do
                    if errors:text() ~= "" then error(AGE_VERIFICATION, 0) end
                end
            elseif not waiting then
                break
            end
            ctx.check_cancel()
            if reason == AGE_VERIFICATION and not age_submitted then
                response = ctx.browser_click(response.url, AGE_CONFIRM)
                age_submitted = true
            else
                response = ctx.browser_snapshot(response.url)
            end
            reason, waiting = verification(ctx, response.text)
        end
        if reason then error(reason, 0) end
        if response.status ~= 200 then error("source_http_" .. response.status, 0) end
        return ctx.html(response.text), response.url ~= "" and response.url or url, response
    end
    function u.diagnostic(failure)
        local detail = tostring(failure)
        local code = detail == BROWSER_VERIFICATION and BROWSER_VERIFICATION
            or detail == AGE_VERIFICATION and AGE_VERIFICATION
            or detail:match("(source_http_%d+)") or "source_refresh_failed"
        return {code = code, detail = detail}
    end
    function u.failed_index(failure)
        return {entries = ctx.array(), pending = rule.pages, complete = false, diagnostics = {u.diagnostic(failure)}}
    end
    function u.next_page(root, page)
        for _, anchor in ipairs(root:select("a")) do
            local next_rel = false
            for token in (anchor:attr("rel") or ""):gmatch("%S+") do if token == "next" then next_rel = true end end
            if next_rel or u.has(anchor, "next") or u.has(anchor, "nextpostslink") then
                return ctx.url_join(page, anchor:attr("href") or "")
            end
        end
    end
    return u
end

local function parse_detail(ctx, u, root, page, fallback)
    local heading = u.first(root, function(node) return node:tag() == "h1" or node:tag() == "h2" end)
    local title = heading and heading:text() or fallback or ""
    local body = u.first(root, function(node) return node:attr("id") == "tab-patch" end)
    if title == "" or not body then error("discovery_structure_changed", 0) end
    local body_links = ctx.array()
    for _, href in ipairs(u.link_urls(body)) do
        local ok, url = pcall(ctx.url_join, page, href)
        if ok then body_links[#body_links + 1] = url end
    end
    local published
    local article = u.ancestor(body, function(node) return node:tag() == "article" end)
    if article then
        local time = u.first(article, function(node)
            return node:tag() == "time" and (u.has(node, "published") or u.has(node, "entry-date"))
        end)
        if time then published = ctx.date(time:attr("datetime") or "") end
    end
    return {
        title = title,
        page = ctx.canonical_url(page),
        steam_ids = ctx.steam_ids(u.link_urls(body)),
        aliases = ctx.array(),
        mirrors = u.mirrors(body, page),
        text = body:text(),
        published_at = published,
        body_links = body_links,
    }
end

local function parse_index(ctx, u, root, page)
    local found = ctx.array()
    for _, card in ipairs(u.walk(root)) do
        if u.has(card, "product") and u.has(card, "type-product")
            and not u.ancestor(card, function(node) return u.has(node, "widget") or u.has(node, "related") end) then
            local title_node = u.first(card, function(node)
                return u.has(node, "woocommerce-loop-product__title") or u.has(node, "name")
            end)
            local links = u.links(card, page, function(_, url)
                return ctx.url_parts(url).path:find("/product/", 1, true)
            end)
            if #links > 0 then
                local title = title_node and title_node:text() or ""
                if title == "" then
                    for _, link in ipairs(links) do if link.label ~= "" then title = link.label; break end end
                end
                if title ~= "" then
                    found[#found + 1] = {
                        title = title,
                        page = ctx.canonical_url(links[1].url),
                        current_step = 1,
                        total_steps = 2,
                    }
                end
            end
        end
    end
    return found, u.next_page(root, page)
end

return {
    meta = {
        name = "Kagura Games 海外",
        pages = {"https://www.kaguragames.com/patch/", "https://www.kaguragames.com/product-category/patches/patch/"},
        page_hosts = {"www.kaguragames.com"},
        download_hosts = {"kaguraserver.com", "kaguragamespatch.com"},
        priority = 20,
    },
    collect_index = function(ctx, rule, previous)
        local u = library(ctx, rule)
        local entries, pending, diagnostics = ctx.array(), ctx.array(), ctx.array()
        local seen, incomplete = {}, false
        local function enqueue(page)
            page = ctx.canonical_url(page)
            if not seen[page] then pending[#pending + 1] = page; seen[page] = true; return true end
            return false
        end
        if previous and previous ~= ctx.null and #previous.pending > 0 then
            entries = previous.entries
            for _, page in ipairs(previous.pending) do enqueue(page) end
        else
            for _, page in ipairs(rule.pages) do enqueue(page) end
        end
        while #pending > 0 do
            ctx.check_cancel()
            local page = pending[1]
            ctx.progress(page)
            local ok, root, final_url = pcall(u.fetch, page)
            if not ok then diagnostics[#diagnostics + 1] = u.diagnostic(root); incomplete = true; break end
            table.remove(pending, 1); seen[ctx.canonical_url(final_url)] = true
            local found, next_page = parse_index(ctx, u, root, final_url)
            if #found == 0 then
                diagnostics[#diagnostics + 1] = {code = "discovery_structure_changed"}; incomplete = true
            end
            for _, entry in ipairs(found) do entries[#entries + 1] = entry end
            if next_page and not enqueue(next_page) then
                diagnostics[#diagnostics + 1] = {code = "discovery_pagination_cycle"}
            end
        end
        local unique, pages = ctx.array(), {}
        for _, entry in ipairs(entries) do
            if not pages[entry.page] then unique[#unique + 1] = entry; pages[entry.page] = true end
        end
        return {entries = unique, pending = pending, complete = #pending == 0 and not incomplete, diagnostics = diagnostics}
    end,
    resolve_detail = function(ctx, rule, state)
        local u = library(ctx, rule)
        local root, final_url = u.fetch(ctx.canonical_url(state.page))
        return {
            current_step = 2,
            total_steps = 2,
            details = {parse_detail(ctx, u, root, final_url, state.title)},
        }
    end
}
