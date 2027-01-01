import { globSync, readFileSync } from 'node:fs'
import { posix } from 'node:path'
import { defineConfig } from 'vitepress'
import { parse } from 'yaml'

const base = new URL(process.env.CI_PAGES_URL || 'http://localhost/').pathname.replace(/\/*$/, '/')
const repo = process.env.CI_PROJECT_URL || 'https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2'
const ref = process.env.CI_COMMIT_SHA || 'main'
const excluded: string[] = []
const sections = new Map<string, { text: string; link: string }[]>()

// npm runs from docs/. Publish only complete guides and the reviewed first journey.
for (const path of globSync('**/*.md', { exclude: ['node_modules/**', '.vitepress/**'] }).sort()) {
  const file = path.replaceAll('\\', '/')
  const header = readFileSync(file, 'utf8').split(/^---\r?$/m)[1]
  const { title, editorial } = parse(header || '{}')
  if (!['existing', 'ready'].includes(editorial?.status)) {
    excluded.push(file)
    continue
  }
  if (file === 'index.md') continue
  const items = sections.get(editorial.section) ?? []
  items.push({ text: title, link: '/' + file.slice(0, -3) })
  sections.set(editorial.section, items)
}

export default defineConfig({
  title: 'NeoC2 Help and Support',
  base,
  srcExclude: excluded,
  appearance: false,
  themeConfig: {
    search: { provider: 'local' },
    nav: [{ text: 'Help home', link: '/' }, { text: 'Run your first script', link: '/start/first-script' }],
    sidebar: Array.from(sections, ([text, items]) => ({ text, items })),
  },
  markdown: {
    config(md) {
      // Keep relative links in the source usable on GitLab. Resolve repository
      // files and archived plans at the exact commit that produced this site.
      md.core.ruler.push('repository-links', state => {
        const source = posix.dirname(state.env.relativePath || 'index.md')
        for (const block of state.tokens) {
          for (const token of block.children ?? []) {
            if (token.type !== 'link_open') continue
            const href = token.attrGet('href')
            if (!href || /^(?:#|\/|\w+:)/.test(href)) continue
            const target = posix.join(source, href)
            if (target.startsWith('../') || excluded.includes(target.split('#')[0])) {
              token.attrSet('href', repo + '/-/blob/' + ref + '/' + posix.join('docs', target))
            }
          }
        }
      })
    },
  },
})
