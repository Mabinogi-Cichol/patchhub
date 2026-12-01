import vue from '@vitejs/plugin-vue'
import { defineConfig, normalizePath, type Plugin } from 'vite'

function cssRenderNonce(): Plugin {
  let patched = false
  return {
    name: 'patchhub-css-render-nonce',
    enforce: 'pre',
    transform(code, id) {
      if (!normalizePath(id).endsWith('/css-render/esm/utils.js')) return
      // Naive UI and its VueUC controls share this stylesheet creation path.
      const createStyle = "const el = document.createElement('style');"
      if (!code.includes(createStyle))
        this.error('CSS Render stylesheet creation changed')
      patched = true
      return code.replace(
        createStyle,
        `${createStyle}
        const nonce = document.querySelector('meta[name="patchhub-style-nonce"]')?.content;
        if (nonce && nonce !== '__PATCHHUB_STYLE_NONCE__') el.nonce = nonce;`,
      )
    },
    generateBundle() {
      if (!patched) this.error('CSS Render stylesheet creation was not found')
    },
  }
}

export default defineConfig({
  base: './',
  plugins: [vue(), cssRenderNonce()],
  build: {
    cssCodeSplit: false,
    license: { fileName: 'licenses.md' },
    rolldownOptions: {
      output: {
        entryFileNames: 'app.js',
        assetFileNames: 'style[extname]',
        codeSplitting: false,
      },
    },
  },
})
