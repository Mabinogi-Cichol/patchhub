import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { setTimeout as delay } from 'node:timers/promises'
import { test } from 'node:test'
import { chromium } from 'playwright'

const files = new Map(
  await Promise.all(
    [
      ['/', 'index.html', 'text/html'],
      ['/app.js', 'app.js', 'application/javascript'],
      ['/style.css', 'style.css', 'text/css'],
    ].map(async ([path, name, type]) => [
      path,
      {
        bytes: await readFile(new URL(`../dist/${name}`, import.meta.url)),
        type,
      },
    ]),
  ),
)
const poster = (
  await readFile(
    new URL(
      '../../../docs/features/remote-web-vue/ux-assets/367520.webp',
      import.meta.url,
    ),
  )
).toString('base64')
const game = {
  game_id: 'current-game',
  appid: 367520,
  name: 'Hollow Knight',
  library: '主库',
}
const previousGame = {
  game_id: 'previous-game',
  appid: 367520,
  name: 'Hollow Knight',
  library: 'microSD',
}
const games = [
  previousGame,
  ...Array.from({ length: 20 }, (_, index) => ({
    game_id: `test-game-${index}`,
    appid: 500000 + index,
    name: `Test Game ${index}`,
  })),
  game,
]
const source = {
  id: 'test-source',
  name: '测试索引源',
  role: 'publisher',
  origin: 'builtin',
  enabled: true,
  script: true,
  checked_at: null,
  interval_hours: 24,
  page_hosts: ['example.test'],
  download_hosts: [],
  status: 'uninitialized',
  entry_count: 0,
}
const key = '741036'
const prompt = '本地测试提示词\n第二行 clipboard fixture'
const lua = 'return {\n  id = "local-fixture",\n}\n'
const focused = (page, locator) => locator.and(page.locator(':focus')).waitFor()

test('the production package works under a nonce CSP on desktop and phone', async () => {
  let acceptUpload
  let releasePreviousReceipt
  let phase = 'applying'
  let previousPhase = 'done'
  let oldTaskUnavailable = false
  let listedGames = games
  let imported = false
  let scriptReadFails = true
  let deleteFails = true
  let intervalFails = true
  let batchFails = false
  let batches = 0
  let releaseBatch
  const batchGate = new Promise((resolve) => { releaseBatch = resolve })
  const settings = []
  const scriptWrites = []
  const addedSource = { ...source, id: 'custom-source', name: '导入测试源', origin: 'custom' }
  const uploadGate = new Promise((resolve) => {
    acceptUpload = resolve
  })
  const previousReceipt = new Promise((resolve) => {
    releasePreviousReceipt = resolve
  })
  const uploads = []
  const artworkQueries = []
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1')
    const json = (value, status = 200) =>
      res
        .writeHead(status, { 'content-type': 'application/json' })
        .end(JSON.stringify(value))
    const body = async () => {
      const chunks = []
      for await (const chunk of req) chunks.push(chunk)
      return Buffer.concat(chunks)
    }
    const staticFile = files.get(url.pathname)
    if (staticFile) {
      const nonce = randomBytes(18).toString('base64url')
      const policy = `default-src 'self'; script-src 'self'; style-src 'self' 'nonce-${nonce}'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`
      res.writeHead(200, {
        'content-type': `${staticFile.type}; charset=utf-8`,
        'content-security-policy': policy,
        ...(url.searchParams.has('deny-clipboard') ? { 'permissions-policy': 'clipboard-write=()' } : {}),
      })
      res.end(
        url.pathname === '/'
          ? staticFile.bytes
              .toString()
              .replace('__PATCHHUB_STYLE_NONCE__', nonce)
          : staticFile.bytes,
      )
      return
    }
    if (req.headers.authorization !== `Bearer ${key}`)
      return json({ code: 'unauthorized' }, 401)
    if (url.pathname === '/api/sources' && req.method === 'GET')
      return json({ sources: imported ? [source, addedSource] : [source], locale: 'ja' })
    if (url.pathname === '/api/sources' && req.method === 'POST') {
      if (JSON.parse(await body()).code === 'bad lua') {
        return json({ code: 'invalid_lua', detail: '语法错误' }, 400)
      }
      imported = true
      return json({ rule: { id: addedSource.id }, task_error: { code: 'update_failed', detail: '来源暂不可用' } })
    }
    if (url.pathname === '/api/sources/test-source/script')
      return json({ code: lua })
    if (url.pathname === '/api/sources/custom-source/script') {
      if (req.method === 'GET') {
        if (scriptReadFails) return json({ code: 'read_failed', detail: '模拟读取失败' }, 503)
        return json({ code: lua })
      }
      const { code } = JSON.parse(await body())
      scriptWrites.push(code)
      if (!code.startsWith('return')) return json({ code: 'invalid_lua', detail: '模拟写入失败' }, 400)
      return json({ rule: { id: addedSource.id } })
    }
    if (url.pathname === '/api/sources/custom-source' && req.method === 'DELETE') {
      if (deleteFails) return json({ code: 'delete_failed', detail: '模拟删除失败' }, 503)
      imported = false
      return json({})
    }
    const field = url.pathname.match(/^\/api\/sources\/custom-source\/(name|interval)$/)?.[1]
    if (field && req.method === 'PUT') {
      settings.push(field)
      const value = JSON.parse(await body())
      if (field === 'interval' && intervalFails) return json({ code: 'interval_failed', detail: '模拟提交失败' }, 503)
      Object.assign(addedSource, value)
      return json({})
    }
    if (url.pathname === '/api/updates' && req.method === 'POST') {
      batches++
      await batchGate
      if (batchFails) return json({ code: 'batch_failed', detail: '模拟启动失败' }, 503)
      return json({ tasks: [] })
    }
    if (url.pathname === '/api/script-prompt')
      return json({ prompt })
    if (url.pathname === '/api/games')
      return json({ games: listedGames })
    if (url.pathname === '/api/games/artwork') {
      artworkQueries.push(url.searchParams.get('appids'))
      return json({
        posters: { [game.appid]: { mime: 'image/webp', base64: poster } },
      })
    }
    if (url.pathname === '/api/games/installations/current') {
      await previousReceipt
      return json({
        installation: {
          submission_id: 'old-submission',
          game: previousGame,
          format: 'zip',
          state: 'started',
          task_id: 'old-task',
        },
      })
    }
    if (
      url.pathname === `/api/games/${game.game_id}/installations` &&
      req.method === 'POST'
    ) {
      const chunks = []
      for await (const chunk of req) chunks.push(chunk)
      uploads.push({
        method: req.method,
        headers: req.headers,
        content: Buffer.concat(chunks).toString(),
      })
      await uploadGate
      return json({ task_id: 'new-task' }, 202)
    }
    if (
      url.pathname === '/api/tasks/new-task' ||
      url.pathname === '/api/tasks/old-task'
    ) {
      const taskId = url.pathname.split('/').at(-1)
      if (taskId === 'old-task' && oldTaskUnavailable)
        return json({ code: 'task_offline', detail: '模拟任务读取失败' }, 503)
      const taskPhase = taskId === 'new-task' ? phase : previousPhase
      const running = taskPhase === 'applying'
      return json({
        task_id: taskId,
        running,
        cancel_requested: false,
        control_error: null,
        error: null,
        progress: {
          stage: 'applying',
          bytes_done: 8,
          total_bytes: 16,
          files_done: 1,
          total_files: 2,
        },
        result: running
          ? null
          : taskPhase === 'done'
            ? { disposition: 'completed', state: 'committed' }
            : { disposition: taskPhase, state: 'rolled_back' },
      })
    }
    json({ code: 'not_found' }, 404)
  })
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  const origin = `http://127.0.0.1:${server.address().port}`
  let browser
  try {
    browser = await chromium.launch({
      args: ['--enable-logging=stderr'],
      executablePath: process.env.PATCHHUB_CHROMIUM,
    })
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      locale: 'zh-CN',
    })
    page.setDefaultTimeout(8000)
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin })
    const errors = []
    const network = []
    page.on('pageerror', (error) => errors.push(error.message))
    page.on('console', (message) => {
      if (
        message.type() === 'error' &&
        message.text().includes('Content Security Policy')
      )
        errors.push(message.text())
    })
    page.on('request', (request) => network.push(request.url()))
    await page.goto(origin)
    const language = page.locator('select[aria-label]')
    await page.getByRole('heading', { name: '连接到宿主' }).waitFor()
    await language.selectOption('zh-TW')
    await page.getByRole('heading', { name: '連線至主機' }).waitFor()
    await language.selectOption('en')
    await page.getByRole('heading', { name: 'Connect to host' }).waitFor()
    await language.selectOption('ja')
    await page.getByRole('heading', { name: 'ホストに接続' }).waitFor()
    assert.equal(await page.locator('html').getAttribute('lang'), 'ja')
    assert.equal(await page.evaluate(() => localStorage.getItem('patchhub.remote.locale')), 'ja')
    await page.reload()
    await page.getByRole('heading', { name: 'ホストに接続' }).waitFor()
    assert.equal(await language.inputValue(), 'ja')
    await language.selectOption('auto')
    await page.getByRole('heading', { name: '连接到宿主' }).waitFor()
    assert.equal(await page.evaluate(() => localStorage.getItem('patchhub.remote.locale')), 'auto')
    await page.evaluate(() => localStorage.removeItem('patchhub.remote.locale'))
    await page.reload()
    await page.evaluate(() => {
      window.cspViolations = []
      document.addEventListener('securitypolicyviolation', (event) =>
        window.cspViolations.push(event.violatedDirective),
      )
    })

    const password = page
      .getByRole('textbox', { name: '访问密钥' })
      .or(page.locator('input[type=password]'))
    await password.fill('000000')
    await page.getByRole('button', { name: '连接', exact: true }).click()
    await page.getByText('密钥不正确，请核对宿主显示的数字。').waitFor()
    await focused(page, password)
    await password.fill(key)
    await page.getByRole('button', { name: '连接', exact: true }).click()

    await page.getByRole('heading', { name: 'パッチのインストール', exact: true }).waitFor()
    await language.selectOption('en')
    await page.getByRole('heading', { name: 'Install patch', exact: true }).waitFor()
    assert.equal(await page.locator('html').getAttribute('lang'), 'en')
    await language.selectOption('zh-CN')
    await page.getByRole('heading', { name: '安装补丁', exact: true }).waitFor()
    const activeNav = page.locator('.remote-nav-item[aria-current="page"]')
    assert.equal(await activeNav.locator('svg rect').count(), 4)
    assert.equal(
      await activeNav.evaluate((el) => getComputedStyle(el).backgroundColor),
      'rgb(43, 36, 68)',
    )
    await page.locator('.game img').first().waitFor()
    assert.equal(
      artworkQueries.flatMap((batch) => batch.split(','))
        .filter((id) => id === '367520').length,
      1,
    )
    const drawer = page.locator('.install-drawer')
    const title = drawer.locator('[tabindex="-1"][id]')
    const closeDrawer = drawer.getByRole('button', { name: '收起安装面板', exact: true })
    const taskEntry = page.locator('.task-entry:visible')
    const viewTask = taskEntry.getByRole('button', { name: '查看任务' })
    const card = page.locator('[data-game-id="current-game"]')
    const otherCard = page.locator('[data-game-id="previous-game"]')
    await drawer.waitFor({ state: 'hidden' })
    await card.scrollIntoViewIfNeeded()
    const viewport = page.locator('.remote-main')
    const scroll = await viewport.evaluate((el) => el.scrollTop)
    assert(scroll > 0)
    const cardWidth = (await card.boundingBox()).width
    await card.click()
    await title.and(page.locator(':focus')).waitFor()
    let bounds = await drawer.boundingBox()
    assert(Math.abs(bounds.x + bounds.width - 1440) < 2)
    assert.equal(bounds.y, 0)
    assert.equal(await viewport.evaluate((el) => el.scrollTop), scroll)
    assert.equal(await page.evaluate(() => document.elementFromPoint(720, 325).matches('.n-drawer-mask')), true)
    await page.mouse.move(720, 325)
    await page.mouse.wheel(0, -600)
    await delay(100)
    assert.equal(await viewport.evaluate((el) => el.scrollTop), scroll)
    assert.equal((await card.boundingBox()).width, cardWidth)
    assert.equal(await card.getAttribute('aria-pressed'), 'true')
    await page.keyboard.press('Escape')
    await drawer.waitFor({ state: 'hidden' })
    await card.and(page.locator(':focus')).waitFor()
    assert.equal(await card.getAttribute('aria-pressed'), 'false')
    assert.equal(await page.locator('.game .selected-tag').count(), 0)
    assert.equal(await viewport.evaluate((el) => el.scrollTop), scroll)
    assert.equal(await taskEntry.count(), 0)
    await page.mouse.wheel(0, -600)
    await page.waitForFunction((before) => document.querySelector('.remote-main').scrollTop < before, scroll)

    await card.click()
    await page.locator('.n-drawer-mask:visible').click({
      position: { x: 16, y: 16 },
    })
    await drawer.waitFor({ state: 'hidden' })
    assert.equal(await taskEntry.count(), 0)
    const search = page.getByRole('textbox', { name: '搜索游戏名或 AppID' })
    await search.fill('no such game')
    await page.getByRole('button', { name: '清除搜索', exact: true }).click()
    await focused(page, search)
    await search.fill('367520')
    assert.equal(await page.locator('.game').count(), 2)
    await card.click()
    const patch = {
      name: 'game.7Z',
      mimeType: 'application/x-7z-compressed',
      buffer: Buffer.from('sample archive'),
    }
    await drawer.locator('input[type=file]').setInputFiles(patch)
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    assert.equal(await taskEntry.count(), 0)
    await card.click()
    await drawer.getByText('game.7Z', { exact: true }).waitFor()
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    await otherCard.click()
    assert.equal(await drawer.getByText('game.7Z', { exact: true }).count(), 0)
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    await card.click()
    await drawer.locator('input[type=file]').setInputFiles(patch)
    releasePreviousReceipt()
    await delay(200)
    assert.equal(
      await page.locator('.panel .tile small').textContent(),
      'AppID 367520 · 主库',
    )
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await page.setViewportSize({ width: 375, height: 820 })
    await title.and(page.locator(':focus')).waitFor()
    bounds = await drawer.boundingBox()
    assert(Math.abs(bounds.x + bounds.width - 375) < 2)
    assert.equal(bounds.y, 0)
    await page
      .getByRole('button', { name: '确认上传并安装', exact: true })
      .click()
    await drawer.getByText('等待宿主确认', { exact: true }).waitFor()
    assert.equal(await drawer.getByRole('progressbar').getAttribute('aria-valuenow'), '100')
    assert.equal(
      await page
        .getByRole('button', { name: '确认上传并安装', exact: true })
        .count(),
      0,
    )
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    await focused(page, viewTask)
    await taskEntry.getByText('等待宿主确认', { exact: true }).waitFor()
    await taskEntry.getByText('AppID 367520 · 主库', { exact: true }).waitFor()
    await card.getByText('上传中', { exact: true }).waitFor()
    assert.equal(await otherCard.locator('.task-tag').count(), 0)
    assert.equal(await page.locator('.game[aria-pressed="true"]').count(), 0)
    await search.fill('Test Game 5')
    assert.equal(await card.count(), 0)
    await viewTask.click()
    await drawer.getByText('等待宿主确认', { exact: true }).waitFor()
    assert.equal(await search.inputValue(), 'Test Game 5')
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    await taskEntry.getByRole('button', { name: '清除搜索并定位' }).click()
    await focused(page, card)
    assert.equal(await search.inputValue(), '')
    assert.equal(await card.getAttribute('aria-pressed'), 'false')
    assert.equal(await card.isDisabled(), true)
    acceptUpload()
    await taskEntry.getByText('正在写入文件', { exact: false }).waitFor()
    await page.setViewportSize({ width: 820, height: 375 })
    await page.locator('.remote-sidebar:visible').waitFor()
    const beforeResult = await viewport.evaluate((el) => {
      el.scrollTo(0, el.scrollHeight)
      return el.scrollTop
    })
    assert(beforeResult > 0)
    phase = 'done'
    const result = drawer.getByText('安装完成', { exact: true })
    await result.waitFor()
    await drawer.getByText('补丁已写入宿主游戏目录。', { exact: true }).waitFor()
    const successColors = await drawer.locator('.status[data-tone="success"] .icon').evaluate((el) =>
      getComputedStyle(el).color.match(/\d+/g).map(Number),
    )
    assert(successColors[1] > Math.max(successColors[0], successColors[2]))
    await drawer.getByText('game.7Z', { exact: true }).waitFor()
    await drawer.getByRole('button', { name: '返回海报墙', exact: true }).waitFor()
    assert.equal(await drawer.locator('input[type=file]').count(), 0)
    assert.equal(await drawer.getByText('将覆盖同名文件', { exact: true }).count(), 0)
    assert.equal(await drawer.getByRole('button', { name: '确认上传并安装' }).count(), 0)
    await title.and(page.locator(':focus')).waitFor()
    assert.equal(await viewport.evaluate((el) => el.scrollTop), beforeResult)
    assert.equal(await page.evaluate(() => document.elementFromPoint(280, 250).matches('.n-drawer-mask')), true)
    await page.mouse.move(280, 250)
    await page.mouse.wheel(0, -600)
    await delay(100)
    assert.equal(await viewport.evaluate((el) => el.scrollTop), beforeResult)
    const resultBounds = await result.boundingBox()
    assert(resultBounds && resultBounds.y + resultBounds.height <= 375)
    assert.equal(await taskEntry.count(), 0)
    assert.equal(uploads.length, 1)
    assert.equal(uploads[0].content, 'sample archive')
    assert.equal(uploads[0].headers['content-type'], 'application/octet-stream')
    assert.equal(uploads[0].headers['x-patch-format'], '7z')
    assert.match(uploads[0].headers['x-submission-id'], /^[0-9a-f-]{36}$/)

    await page.setViewportSize({ width: 375, height: 820 })
    await page.getByRole('button', { name: '打开一级菜单' }).waitFor()
    await page.keyboard.press('Escape')
    await drawer.waitFor({ state: 'hidden' })
    await taskEntry.getByText('安装完成', { exact: true }).waitFor()
    await focused(page, viewTask)
    assert.equal(await card.locator('.task-tag').count(), 0)
    await otherCard.click()
    await drawer.getByRole('button', { name: '选择文件', exact: true }).waitFor()
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    await taskEntry.getByText('安装完成', { exact: true }).waitFor()
    await taskEntry.getByRole('button', { name: '关闭任务提示' }).click()
    await taskEntry.waitFor({ state: 'hidden' })
    await card.click()
    await drawer.getByRole('button', { name: '选择文件', exact: true }).waitFor()
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    await page.getByRole('button', { name: '打开一级菜单' }).click()
    await page.getByText('订阅源', { exact: true }).click()
    await page.getByRole('heading', { name: '订阅源', exact: true }).waitFor()
    const sourceToolbar = page.locator('.sources-toolbar')
    assert.equal(await sourceToolbar.getByRole('button', { name: '刷新' }).locator('svg').count(), 1)
    assert.equal(
      await sourceToolbar.locator('.btn').first().evaluate((el) => getComputedStyle(el).backgroundColor),
      'rgb(35, 42, 57)',
    )
    const manageBuiltIn = page.getByRole('button', { name: `管理：${source.name}`, exact: true })
    await manageBuiltIn.click()
    const sourceDrawer = page.getByRole('dialog', { name: source.name })
    assert((await sourceDrawer.boundingBox()).x >= 0)
    await sourceDrawer.getByRole('button', { name: '保存设置', exact: true }).waitFor()
    const viewScript = sourceDrawer.getByRole('button', { name: '查看脚本' })
    await viewScript.click()
    const readonly = page.getByRole('dialog', { name: '查看内置脚本' })
    const code = readonly.locator('textarea')
    await page.waitForFunction(() => document.querySelector('#lua-source')?.value.startsWith('return'))
    await sourceDrawer.waitFor({ state: 'hidden' })
    assert.equal(await code.getAttribute('readonly'), '')
    assert.equal(await code.inputValue(), lua)
    await code.click()
    await focused(page, code)
    const codeBox = await code.boundingBox()
    await page.mouse.move(codeBox.x + 14, codeBox.y + 21)
    await page.mouse.down()
    await page.mouse.move(codeBox.x + 65, codeBox.y + 21, { steps: 6 })
    await page.mouse.up()
    await page.keyboard.press('Shift+ArrowRight')
    const readClipboard = () => page.evaluate(() => navigator.clipboard.readText())
    const writeClipboard = (value) => page.evaluate((text) => navigator.clipboard.writeText(text), value)
    const selectedCode = await code.evaluate((area) => area.value.slice(area.selectionStart, area.selectionEnd))
    assert(selectedCode.length > 0)
    await writeClipboard('before read-only copy')
    await page.keyboard.press('Control+C')
    await page.waitForFunction((expected) => navigator.clipboard.readText().then((text) => text === expected), selectedCode)
    await page.keyboard.press('Control+V')
    await page.keyboard.type('x')
    assert.equal(await code.inputValue(), lua)
    assert.equal(
      await page.getByRole('button', { name: '保存脚本' }).count(),
      0,
    )
    await page.locator('.editor .action-row').getByRole('button', { name: '关闭', exact: true }).click()
    await focused(page, viewScript)
    await page.keyboard.press('Escape')
    await focused(page, manageBuiltIn)
    const importScript = sourceToolbar.getByRole('button', { name: '导入脚本', exact: true })
    await importScript.click()
    const importDialog = page.getByRole('dialog', { name: '导入 Lua 脚本' })
    await importDialog.locator('.filebox').waitFor()
    await page.waitForFunction(() => document.querySelector('.editor')?.getBoundingClientRect().width === 357)
    const copy = importDialog.getByRole('button', { name: '复制提示词' })
    const editor = importDialog.locator('textarea')
    await importDialog.locator('input[type=file]').setInputFiles({
      name: 'source.lua', mimeType: 'text/plain', buffer: Buffer.from(lua),
    })
    await page.waitForFunction((text) => document.querySelector('#lua-source')?.value === text, lua)
    await editor.click()
    await focused(page, editor)
    const box = await editor.boundingBox()
    await page.mouse.move(box.x + 14, box.y + 21)
    await page.mouse.down()
    await page.mouse.move(box.x + 110, box.y + 46, { steps: 8 })
    await page.mouse.up()
    assert(await editor.evaluate((area) => area.selectionEnd > area.selectionStart))
    await importDialog.locator('summary').click()
    await writeClipboard('before automatic copy')
    await copy.click()
    await importDialog.getByText('已复制', { exact: true }).waitFor()
    await focused(page, copy)
    assert.equal((await readClipboard()).replaceAll('\r\n', '\n'), prompt)
    await editor.click()
    await page.keyboard.press('Control+A')
    await page.keyboard.press('Control+V')
    assert.equal(await editor.inputValue(), prompt)
    await writeClipboard('before manual copy')
    await page.evaluate(() => {
      const clipboard = navigator.clipboard
      Object.defineProperty(navigator, 'clipboard', { configurable: true, value: undefined })
      const execute = document.execCommand
      document.execCommand = (command, ...args) => command === 'copy' ? false : execute.call(document, command, ...args)
      window.restoreClipboard = () => {
        Object.defineProperty(navigator, 'clipboard', { value: clipboard })
        document.execCommand = execute
      }
    })
    await copy.click()
    await importDialog.getByText(/自动复制失败，已选中提示词/).waitFor()
    await focused(page, importDialog.locator('.prompt-text'))
    assert.equal(await page.evaluate(() => getSelection().toString()), prompt)
    await page.evaluate(() => window.restoreClipboard())
    assert.equal(await readClipboard(), 'before manual copy')
    await page.keyboard.press('Control+C')
    assert.equal((await readClipboard()).replaceAll('\r\n', '\n'), prompt)
    await editor.fill('bad lua')
    await page.locator('.editor').getByRole('button', { name: '导入脚本', exact: true }).click()
    await page.getByText('invalid_lua：语法错误').waitFor()
    assert.equal(await editor.inputValue(), 'bad lua')
    await editor.fill('return {}')
    await page.locator('.editor').getByRole('button', { name: '导入脚本', exact: true }).click()
    await page.getByText('脚本已保存').waitFor()
    await page.getByText('首次更新未启动').waitFor()
    await focused(page, importScript)

    const manageCustom = page.getByRole('button', { name: '管理：导入测试源', exact: true })
    await manageCustom.click()
    const customDrawer = page.locator('.source-drawer')
    const interval = customDrawer.getByRole('spinbutton', { name: '自动更新间隔（小时）' })
    const saveSettings = customDrawer.getByRole('button', { name: '保存设置', exact: true })
    await interval.fill('-1')
    await customDrawer.getByText('请输入大于或等于 0 的整数。', { exact: true }).waitFor()
    assert.equal(await interval.getAttribute('aria-invalid'), 'true')
    assert.equal(await saveSettings.isDisabled(), true)
    await interval.fill('12')
    await customDrawer.getByRole('textbox', { name: '来源名称' }).fill('已改名的来源')
    await saveSettings.click()
    await customDrawer.getByText('部分设置已保存', { exact: true }).waitFor()
    await customDrawer.getByText(/自动更新间隔未保存/).waitFor()
    assert.equal(await interval.inputValue(), '12')
    assert.deepEqual(settings, ['name', 'interval'])
    intervalFails = false
    await saveSettings.click()
    await customDrawer.waitFor({ state: 'hidden' })
    assert.deepEqual(settings, ['name', 'interval', 'interval'])

    await page.getByRole('button', { name: '管理：已改名的来源', exact: true }).click()
    const editScript = customDrawer.getByRole('button', { name: '编辑脚本' })
    await editScript.click()
    const editDialog = page.getByRole('dialog', { name: '编辑 Lua 脚本' })
    const saveScript = editDialog.getByRole('button', { name: '保存脚本' })
    await editDialog.getByText('脚本读取失败', { exact: true }).waitFor()
    assert.equal(await saveScript.isDisabled(), true)
    assert.deepEqual(scriptWrites, [])
    scriptReadFails = false
    await editDialog.getByRole('button', { name: '重新读取脚本' }).click()
    const edit = editDialog.locator('textarea')
    await page.waitForFunction((text) => document.querySelector('#lua-source')?.value === text, lua)
    await edit.click()
    await focused(page, edit)
    await writeClipboard('invalid paste')
    await page.keyboard.press('Control+A')
    await page.keyboard.press('Control+V')
    await saveScript.click()
    await editDialog.getByText('脚本未保存', { exact: true }).waitFor()
    assert.equal(await edit.inputValue(), 'invalid paste')
    await edit.click()
    await writeClipboard(lua)
    await page.keyboard.press('Control+A')
    await page.keyboard.press('Control+V')
    await page.keyboard.press('Control+End')
    await page.keyboard.type('-- edited')
    await saveScript.click()
    await focused(page, editScript)
    assert.deepEqual(scriptWrites, ['invalid paste', `${lua}-- edited`])

    const deleteSource = customDrawer.getByRole('button', { name: '删除来源', exact: true })
    await deleteSource.click()
    const confirm = page.getByRole('alertdialog')
    const cancelDelete = confirm.getByRole('button', { name: '取消', exact: true })
    const submitDelete = confirm.getByRole('button', { name: '删除来源', exact: true })
    await focused(page, cancelDelete)
    await page.keyboard.press('Tab')
    await focused(page, submitDelete)
    await page.keyboard.press('Tab')
    await focused(page, confirm.getByRole('button', { name: '关闭删除确认' }))
    await page.keyboard.press('Shift+Tab')
    await focused(page, submitDelete)
    await page.keyboard.press('Escape')
    await focused(page, deleteSource)
    await deleteSource.click()
    await submitDelete.click()
    await confirm.getByText('来源未删除', { exact: true }).waitFor()
    await focused(page, submitDelete)
    deleteFails = false
    await submitDelete.click()
    await focused(page, manageBuiltIn)

    const updateAll = sourceToolbar.getByRole('button', { name: '更新全部', exact: true })
    await updateAll.dblclick({ delay: 50 })
    const starting = sourceToolbar.getByRole('button', { name: '正在启动更新', exact: true })
    assert.equal(await starting.isDisabled(), true)
    const response = page.waitForResponse((item) => item.url().endsWith('/api/updates'))
    releaseBatch()
    await response
    await page.getByText('没有需要更新的来源', { exact: true }).waitFor()
    assert.equal(batches, 1)
    batchFails = true
    await updateAll.click()
    await page.getByText('批量更新未启动', { exact: true }).waitFor()
    assert.equal(batches, 2)

    assert.equal(
      await page.evaluate(() => document.documentElement.scrollWidth),
      375,
    )
    assert((await page.locator('style[cssr-id]').count()) > 0)
    assert.deepEqual(
      await page
        .locator('style[cssr-id]')
        .evaluateAll((styles) =>
          styles
            .filter((style) => !style.nonce || !style.sheet)
            .map((style) => style.getAttribute('cssr-id')),
        ),
      [],
    )
    assert.deepEqual(await page.evaluate(() => window.cspViolations), [])
    assert.deepEqual(errors, [])
    assert(network.every((url) => url.startsWith(origin)))

    const oldTaskResponse = () => page.waitForResponse((response) =>
      response.url().endsWith('/api/tasks/old-task'),
    )
    const oldTaskEnded = () => page.waitForFunction(() => {
      const card = document.querySelector('[data-game-id="previous-game"]')
      return card && !card.hasAttribute('aria-disabled')
    })
    const reconnect = async () => {
      await page.reload()
      await password.fill(key)
      await page.getByRole('button', { name: '连接', exact: true }).click()
    }
    const historyLoaded = oldTaskResponse()
    await reconnect()
    await historyLoaded
    await taskEntry.getByText('安装完成', { exact: true }).waitFor()
    assert.equal(await drawer.isVisible(), false)

    previousPhase = 'applying'
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    oldTaskUnavailable = true
    await reconnect()
    await taskEntry.getByText('无法读取安装状态', { exact: true }).waitFor()
    await otherCard.getByText('待重查', { exact: true }).waitFor()
    assert.equal(await card.locator('.task-tag').count(), 0)
    await viewTask.click()
    await drawer.getByText('AppID 367520 · microSD', { exact: true }).waitFor()
    oldTaskUnavailable = false
    await drawer.getByRole('button', { name: '重查状态', exact: true }).click()
    await drawer.getByText('正在写入文件', { exact: true }).waitFor()
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    listedGames = games.filter((entry) => entry.game_id !== previousGame.game_id)
    await page.getByRole('button', { name: '刷新', exact: true }).click()
    await taskEntry.getByText('当前游戏列表中没有此实例。', { exact: true }).waitFor()
    assert.equal(await taskEntry.getByRole('button', { name: '定位游戏' }).count(), 0)
    listedGames = games
    await page.getByRole('button', { name: '刷新', exact: true }).click()
    await taskEntry.getByRole('button', { name: '定位游戏' }).click()
    await focused(page, otherCard)
    await taskEntry.getByText('正在写入文件', { exact: false }).waitFor()
    const openMenu = page.getByRole('button', { name: '打开一级菜单' })
    await openMenu.click()
    const menu = page.getByRole('navigation', { name: '一级菜单' })
    await menu.waitFor()
    const completedWithMenu = oldTaskResponse()
    previousPhase = 'done'
    await completedWithMenu
    await oldTaskEnded()
    assert.equal(await drawer.isVisible(), false)
    await page.keyboard.press('Escape')
    await result.waitFor()
    await title.and(page.locator(':focus')).waitFor()

    previousPhase = 'applying'
    await reconnect()
    await taskEntry.waitFor()
    await openMenu.click()
    await menu.getByText('订阅源', { exact: true }).click()
    await page.getByRole('heading', { name: '订阅源', exact: true }).waitFor()
    previousPhase = 'done'
    await oldTaskEnded()
    assert.equal(await drawer.isVisible(), false)
    await openMenu.click()
    await menu.getByText('安装补丁', { exact: true }).click()
    await otherCard.waitFor()
    assert.equal(await drawer.isVisible(), false)
    await taskEntry.getByText('安装完成', { exact: true }).waitFor()
    await otherCard.click()
    await result.waitFor()

    for (const [taskPhase, label] of [['failed', '安装失败'], ['cancelled', '安装已取消']]) {
      previousPhase = 'applying'
      await reconnect()
      await taskEntry.waitFor()
      await viewTask.focus()
      previousPhase = taskPhase
      await taskEntry.getByText(label, { exact: true }).waitFor()
      await focused(page, viewTask)
      assert.equal(await drawer.isVisible(), false)
      await viewTask.click()
      await drawer.getByText(label, { exact: true }).waitFor()
      assert.equal(await drawer.locator('input[type=file]').count(), 0)
      await drawer.getByText('ZIP 补丁', { exact: true }).waitFor()
      await drawer.getByRole('button', { name: '返回海报墙', exact: true }).click()
      await drawer.waitFor({ state: 'hidden' })
      await otherCard.click()
      await drawer.getByRole('button', { name: '选择文件', exact: true }).waitFor()
      assert.equal(await drawer.getByText(label, { exact: true }).count(), 0)
    }
    assert.deepEqual(errors, [])
  } finally {
    releaseBatch()
    releasePreviousReceipt()
    acceptUpload()
    await browser?.close()
    await new Promise((resolve) => server.close(resolve))
  }
})
