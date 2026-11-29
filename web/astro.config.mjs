import { defineConfig } from 'astro/config'
import tailwindcss from '@tailwindcss/vite'
import sitemap from '@astrojs/sitemap'

export default defineConfig({
  base: '/',
  trailingSlash: 'always',
  site: 'https://scout4all.com/',
  // /en/ is the home page under a second address: its canonical is /
  integrations: [sitemap({ filter: (page) => page !== 'https://scout4all.com/en/' })],
  vite: {
    plugins: [tailwindcss()]
  },
  experimental: {
    fonts: [{
      provider: "local",
      name: "InterLocal",
      cssVariable: "--font-inter",
      variants: [
        {
          weight: 400,
          style: "normal",
          src: ["./src/assets/fonts/Inter-Regular.woff2"]
        },
        {
          weight: 600,
          style: "normal",
          src: ["./src/assets/fonts/Inter-SemiBold.woff2"]
        },
        {
          weight: 700,
          style: "normal",
          src: ["./src/assets/fonts/Inter-Bold.woff2"]
        }
      ]
    },
    {
      provider: "local",
      name: "InterLocalDisplay",
      cssVariable: "--font-inter-display",
      variants: [
        {
          weight: 400,
          style: "normal",
          src: ["./src/assets/fonts/InterDisplay-Regular.woff2"]
        },
        {
          weight: 500,
          style: "normal",
          src: ["./src/assets/fonts/InterDisplay-Medium.woff2"]
        },
        {
          weight: 600,
          style: "normal",
          src: ["./src/assets/fonts/InterDisplay-SemiBold.woff2"]
        }
      ]
    },
    {
      provider: "local",
      name: "PlexMonoLocal",
      cssVariable: "--font-plex-mono",
      variants: [
        {
          weight: 400,
          style: "normal",
          src: ["./src/assets/fonts/IBMPlexMono-Regular.ttf"]
        },
        {
          weight: 600,
          style: "normal",
          src: ["./src/assets/fonts/IBMPlexMono-SemiBold.ttf"]
        }
      ]
    }]
  }
})
