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

test('the production package works under a nonce CSP on desktop and phone', async () => {
  let acceptUpload
  let releasePreviousReceipt
  let phase = 'applying'
  let previousPhase = 'done'
  let imported = false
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
    const staticFile = files.get(url.pathname)
    if (staticFile) {
      const nonce = randomBytes(18).toString('base64url')
      const policy = `default-src 'self'; script-src 'self'; style-src 'self' 'nonce-${nonce}'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`
      res.writeHead(200, {
        'content-type': `${staticFile.type}; charset=utf-8`,
        'content-security-policy': policy,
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
      return json({ sources: imported ? [source, addedSource] : [source] })
    if (url.pathname === '/api/sources' && req.method === 'POST') {
      const chunks = []
      for await (const chunk of req) chunks.push(chunk)
      if (JSON.parse(Buffer.concat(chunks)).code === 'bad lua') {
        return json({ code: 'invalid_lua', detail: '语法错误' }, 400)
      }
      imported = true
      return json({ rule: { id: addedSource.id }, task_error: { code: 'update_failed', detail: '来源暂不可用' } })
    }
    if (url.pathname === '/api/sources/test-source/script')
      return json({ code: 'return {}' })
    if (url.pathname === '/api/script-prompt')
      return json({ prompt: '本地测试提示词' })
    if (url.pathname === '/api/games')
      return json({ games })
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
    })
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
    await password.fill(key)
    await page.getByRole('button', { name: '连接', exact: true }).click()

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
    const taskEntry = page.locator('.task-entry')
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
    await page.mouse.move(16, 64)
    await page.mouse.wheel(0, 600)
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(resolve)))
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

    await card.click()
    await page.locator('.n-drawer-mask:visible').click({
      position: { x: 16, y: 16 },
    })
    await drawer.waitFor({ state: 'hidden' })
    assert.equal(await taskEntry.count(), 0)
    const search = page.getByRole('textbox', { name: '搜索游戏名或 AppID' })
    await search.fill('367520')
    assert.equal(await page.locator('.game').count(), 2)
    await card.click()
    const patch = {
      name: 'game.ZIP',
      mimeType: 'application/zip',
      buffer: Buffer.from('sample archive'),
    }
    await drawer.locator('input[type=file]').setInputFiles(patch)
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    assert.equal(await taskEntry.count(), 0)
    await card.click()
    await drawer.getByText('game.ZIP', { exact: true }).waitFor()
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    await otherCard.click()
    assert.equal(await drawer.getByText('game.ZIP', { exact: true }).count(), 0)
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
    await page.getByText('正在上传', { exact: true }).waitFor()
    assert.equal(
      await page.getByText('等待宿主接收', { exact: true }).count(),
      0,
    )
    assert.equal(
      await page
        .getByRole('button', { name: '确认上传并安装', exact: true })
        .count(),
      0,
    )
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    await taskEntry.and(page.locator(':focus')).waitFor()
    await taskEntry.getByText('正在上传', { exact: false }).waitFor()
    assert.equal(await page.locator('.game[aria-pressed="true"]').count(), 0)
    await taskEntry.click()
    await drawer.getByText('正在上传', { exact: true }).waitFor()
    await closeDrawer.click()
    await drawer.waitFor({ state: 'hidden' })
    acceptUpload()
    await taskEntry.getByText('正在写入文件', { exact: false }).waitFor()
    await page.setViewportSize({ width: 820, height: 375 })
    phase = 'done'
    const result = drawer.getByText('安装完成', { exact: true })
    await result.waitFor()
    await drawer.getByText('补丁已写入宿主游戏目录。', { exact: true }).waitFor()
    const successColors = await drawer.locator('.status[data-tone="success"] .icon').evaluate((el) =>
      getComputedStyle(el).color.match(/\d+/g).map(Number),
    )
    assert(successColors[1] > Math.max(successColors[0], successColors[2]))
    await drawer.getByText('game.ZIP', { exact: true }).waitFor()
    await drawer.getByRole('button', { name: '返回海报墙', exact: true }).waitFor()
    assert.equal(await drawer.locator('input[type=file]').count(), 0)
    assert.equal(await drawer.getByText('将覆盖同名文件', { exact: true }).count(), 0)
    assert.equal(await drawer.getByRole('button', { name: '确认上传并安装' }).count(), 0)
    await title.and(page.locator(':focus')).waitFor()
    const resultBounds = await result.boundingBox()
    assert(resultBounds && resultBounds.y + resultBounds.height <= 375)
    assert.equal(await taskEntry.count(), 0)
    assert.equal(uploads.length, 1)
    assert.equal(uploads[0].content, 'sample archive')
    assert.equal(uploads[0].headers['content-type'], 'application/octet-stream')
    assert.equal(uploads[0].headers['x-patch-format'], 'zip')
    assert.match(uploads[0].headers['x-submission-id'], /^[0-9a-f-]{36}$/)

    await page.setViewportSize({ width: 375, height: 820 })
    await page.keyboard.press('Escape')
    await drawer.waitFor({ state: 'hidden' })
    await card.and(page.locator(':focus')).waitFor()
    assert.equal(await taskEntry.count(), 0)
    await page.getByRole('button', { name: '打开一级菜单' }).click()
    await page.getByText('订阅源', { exact: true }).click()
    await page.getByRole('heading', { name: '订阅源', exact: true }).waitFor()
    const sourceToolbar = page.locator('.sources-toolbar')
    assert.equal(await sourceToolbar.getByRole('button', { name: '刷新' }).locator('svg').count(), 1)
    assert.equal(
      await sourceToolbar.locator('.btn').first().evaluate((el) => getComputedStyle(el).backgroundColor),
      'rgb(35, 42, 57)',
    )
    await page.getByRole('button', { name: '管理', exact: true }).click()
    const sourceDrawer = page.getByRole('dialog', { name: source.name })
    assert((await sourceDrawer.boundingBox()).x >= 0)
    await sourceDrawer.getByRole('button', { name: '保存设置', exact: true }).waitFor()
    await page.getByRole('button', { name: '查看脚本' }).click()
    const code = page.locator('textarea').last()
    await code.waitFor()
    await sourceDrawer.waitFor({ state: 'hidden' })
    assert.equal(await code.getAttribute('readonly'), '')
    assert.equal(await code.inputValue(), 'return {}')
    assert.equal(
      await page.getByRole('button', { name: '保存脚本' }).count(),
      0,
    )
    await page.locator('.editor .action-row').getByRole('button', { name: '关闭', exact: true }).click()
    await sourceDrawer.waitFor()
    await page.keyboard.press('Escape')
    await page.getByRole('button', { name: '导入脚本', exact: true }).click()
    const importDialog = page.getByRole('dialog', { name: '导入 Lua 脚本' })
    await importDialog.locator('.filebox').waitFor()
    assert.equal((await importDialog.boundingBox()).width, 357)
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', { value: undefined })
      document.execCommand = () => false
    })
    await page.locator('.editor summary').click()
    await page.getByRole('button', { name: '复制提示词' }).click()
    await page.getByText('自动复制失败，已选中提示词，可手动复制。').waitFor()
    const editor = page.locator('.editor textarea:visible')
    await editor.fill('bad lua')
    await page.locator('.editor').getByRole('button', { name: '导入脚本', exact: true }).click()
    await page.getByText('invalid_lua：语法错误').waitFor()
    assert.equal(await editor.inputValue(), 'bad lua')
    await editor.fill('return {}')
    await page.locator('.editor').getByRole('button', { name: '导入脚本', exact: true }).click()
    await page.getByText('脚本已保存').waitFor()
    await page.getByText('首次更新未启动').waitFor()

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
      return card && !card.disabled
    })
    const reconnect = async () => {
      await page.reload()
      await password.fill(key)
      await page.getByRole('button', { name: '连接', exact: true }).click()
    }
    const historyLoaded = oldTaskResponse()
    await reconnect()
    await historyLoaded
    await oldTaskEnded()
    assert.equal(await drawer.isVisible(), false)
    assert.equal(await taskEntry.count(), 0)

    previousPhase = 'applying'
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await reconnect()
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
    assert.equal(await taskEntry.count(), 0)
    await otherCard.click()
    await result.waitFor()

    for (const [taskPhase, label] of [['failed', '安装失败'], ['cancelled', '安装已取消']]) {
      previousPhase = 'applying'
      await reconnect()
      await taskEntry.waitFor()
      await taskEntry.focus()
      previousPhase = taskPhase
      await taskEntry.waitFor({ state: 'hidden' })
      await otherCard.and(page.locator(':focus')).waitFor()
      assert.equal(await drawer.isVisible(), false)
      await otherCard.click()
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
    releasePreviousReceipt()
    acceptUpload()
    await browser?.close()
    await new Promise((resolve) => server.close(resolve))
  }
})
