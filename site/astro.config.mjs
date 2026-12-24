// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import luau from '@shikijs/langs/luau';
import kulisa from '../editors/vscode/syntaxes/kulisa.tmLanguage.json' with { type: 'json' };

// GitHub Pages serves the site under /Kulisa/; with a custom domain, set KULISA_SITE_BASE=/.
const site = process.env.KULISA_SITE_URL ?? 'https://nikolchaa.github.io';
const base = process.env.KULISA_SITE_BASE ?? '/Kulisa';

export default defineConfig({
	site,
	base,
	trailingSlash: 'always',
	vite: {
		// Pages import the screenshots in ../docs/media.
		server: { fs: { allow: ['..'] } },
	},
	integrations: [
		starlight({
			title: 'Kulisa',
			description: 'A fast, fully customizable visual novel and narrative game engine, written in Rust.',
			logo: { src: './src/assets/logo.svg', alt: 'Kulisa' },
			favicon: '/favicon.svg',
			social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/nikolchaa/Kulisa' }],
			editLink: { baseUrl: 'https://github.com/nikolchaa/Kulisa/edit/main/site/' },
			customCss: [
				'@fontsource/inter/400.css',
				'@fontsource/inter/500.css',
				'@fontsource/inter/600.css',
				'@fontsource/jetbrains-mono/400.css',
				'./src/styles/kulisa.css',
			],
			expressiveCode: {
				// kulisa embeds Luau, so Luau loads first.
				shiki: { langs: [...luau, /** @type {any} */ (kulisa)] },
				styleOverrides: { borderRadius: '8px', codeFontFamily: "'JetBrains Mono', ui-monospace, monospace" },
			},
			sidebar: [
				{
					label: 'Start here',
					items: [
						{ label: 'Installation', slug: 'start/install' },
						{ label: 'Your first game', slug: 'start/first-game' },
						{ label: 'The launcher', slug: 'start/launcher' },
						{ label: 'Editor setup', slug: 'start/editor' },
						{ label: 'Building and shipping', slug: 'start/building' },
						{ label: 'Play the demos', slug: 'play' },
					],
				},
				{
					label: 'Story language',
					items: [
						{ label: 'Overview', slug: 'story' },
						{ label: 'Dialogue and text', slug: 'story/dialogue' },
						{ label: 'Choices and flow', slug: 'story/flow' },
						{ label: 'Variables and Luau', slug: 'story/variables' },
						{ label: 'Stage and sound', slug: 'story/stage' },
						{ label: 'Movement', slug: 'story/movement' },
						{ label: 'Saves and updates', slug: 'story/saves' },
						{ label: 'Translations', slug: 'story/translations' },
						{ label: 'Accessibility', slug: 'story/accessibility' },
						{ label: 'Errors', slug: 'story/errors' },
						{ label: 'Cheat sheet', slug: 'story/cheat-sheet' },
					],
				},
				{
					label: 'Guides',
					items: [
						{ label: 'Templates', slug: 'guides/templates' },
						{ label: 'classic-vn', slug: 'guides/classic-vn' },
						{ label: 'desktop-os', slug: 'guides/desktop-os' },
						{ label: 'text-rpg', slug: 'guides/text-rpg' },
						{ label: 'Coming from Ren\'Py', slug: 'guides/renpy' },
					],
				},
				{
					label: 'Luau API',
					collapsed: true,
					items: [
						{ label: 'Overview', slug: 'api' },
						{ label: 'Game settings', slug: 'api/settings' },
						{ label: 'Display and window', slug: 'api/display' },
						{ label: 'Pictures, text and layers', slug: 'api/nodes' },
						{ label: 'Animation and time', slug: 'api/animation' },
						{ label: 'Events and input', slug: 'api/input' },
						{ label: 'Clicking and dragging', slug: 'api/interaction' },
						{ label: 'Screens', slug: 'api/screens' },
						{ label: 'Widgets', slug: 'api/widgets' },
						{ label: 'Sound and video', slug: 'api/sound' },
						{ label: 'Running the story', slug: 'api/story' },
						{ label: 'Saves and data', slug: 'api/saves' },
						{ label: 'Languages and speech', slug: 'api/languages' },
						{ label: 'Files', slug: 'api/files' },
						{ label: 'Shaders and transitions', slug: 'api/shaders' },
						{ label: 'Particles', slug: 'api/particles' },
						{ label: 'Meshes', slug: 'api/meshes' },
						{ label: 'Motion and vibration', slug: 'api/motion' },
						{ label: 'Steam', slug: 'api/steam' },
						{ label: 'Live reload', slug: 'api/live-reload' },
					],
				},
				{
					label: 'Reference',
					items: [
						{ label: 'Performance', slug: 'performance' },
						{ label: 'Changelog', link: 'https://github.com/nikolchaa/Kulisa/blob/main/CHANGELOG.md', attrs: { target: '_blank' } },
						{ label: 'Contributing', link: 'https://github.com/nikolchaa/Kulisa/blob/main/CONTRIBUTING.md', attrs: { target: '_blank' } },
						{ label: 'Design and decisions', link: 'https://github.com/nikolchaa/Kulisa/blob/main/docs/DESIGN.md', attrs: { target: '_blank' } },
					],
				},
			],
		}),
	],
});
