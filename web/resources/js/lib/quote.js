// What fixing each kind of issue does for a site, in plain words, and the
// pre-filled messages behind the "Request a quote" buttons.
//
// Gains describe the usual effect of a fix. They are not promises of a
// ranking or traffic number, so they say "helps" rather than "will".

const GAINS = {
    availability: {
        short: 'Visitors stop landing on error pages',
        long: 'Every page you link to loads again, so visitors stay instead of leaving, and Google keeps those pages in its results.',
    },
    links: {
        short: 'Visitors and Google reach every page',
        long: 'Working links keep people moving through your site and let Google find and value all of your pages.',
    },
    redirects: {
        short: 'Pages open faster, with no detours',
        long: 'Links that go straight to the final address load quicker and pass their full value to the page.',
    },
    images: {
        short: 'Pictures show up for every visitor',
        long: 'Broken images make a site look neglected. Fixing them restores trust and keeps image search traffic.',
    },
    content: {
        short: 'More people click your site in Google',
        long: 'Clear, unique titles and descriptions are what people read in the search results, so they decide whether to click you or a competitor.',
    },
    accessibility: {
        short: 'Everyone can use your site',
        long: 'Screen-reader users, older visitors and phone users can read and navigate the pages, and Google understands their structure better.',
    },
    indexability: {
        short: 'Your important pages can appear in Google',
        long: 'Pages that are blocked or hidden by mistake cannot show in search at all. Fixing this makes them findable again.',
    },
    international: {
        short: 'Each visitor sees the right language',
        long: 'Google shows your Swahili, English or other language pages to the people who speak that language.',
    },
    security: {
        short: 'Browsers trust your site',
        long: 'No "not secure" warnings for visitors, and their data is protected. Google prefers secure sites.',
    },
    structured_data: {
        short: 'Richer listings in Google',
        long: 'Correct structured data lets Google show your business name, logo and details more clearly in results.',
    },
    mobile: {
        short: 'Works well on phones',
        long: 'Most visitors arrive on a phone. A page that fits the screen keeps them reading, and Google ranks mobile-friendly pages first.',
    },
    performance: {
        short: 'Pages load smoothly',
        long: 'Pages that do not jump around while loading feel faster and keep visitors from leaving.',
    },
    sitemaps: {
        short: 'Google finds new pages sooner',
        long: 'A clean sitemap tells Google exactly which pages to show, so new and updated pages appear in search faster.',
    },
    crawl_efficiency: {
        short: 'Google spends its time on pages that matter',
        long: 'Fewer duplicate and junk addresses means Google crawls and refreshes your real pages more often.',
    },
    regressions: {
        short: 'Undo recent damage before it costs visitors',
        long: 'Something that used to work broke since the last check. Fixing it quickly stops the loss of visitors and rankings.',
    },
};

const FALLBACK = {
    short: 'A healthier, more visible site',
    long: 'Fixing this removes a problem that makes the site harder to find or use.',
};

export function gain(category) {
    return GAINS[category] ?? FALLBACK;
}

/** The plain-text inquiry: the site, its verdict, the issues and the report link. */
export function quoteMessage({ host, verdict, items, reportUrl, focus }) {
    const lines = [`Hello, I checked ${host} with SEO Check and would like a quote to fix the problems it found.`, ''];
    if (focus) {
        lines.push(`Problem: ${focus.title} (${focus.affected} ${focus.affected === 1 ? 'page' : 'pages'})`);
        lines.push(`What I want: ${gain(focus.category).short}.`);
    } else {
        if (verdict) lines.push(`Result: ${verdict}`);
        lines.push('Main problems:');
        for (const it of items.slice(0, 5)) {
            lines.push(`- ${it.title} (${it.affected} ${it.affected === 1 ? 'page' : 'pages'})`);
        }
        if (items.length > 5) lines.push(`- and ${items.length - 5} more`);
    }
    lines.push('', `Report: ${reportUrl}`);
    return lines.join('\n');
}

export function whatsappHref(number, text) {
    return number ? `https://wa.me/${number}?text=${encodeURIComponent(text)}` : null;
}

export function mailtoHref(email, subject, body) {
    return email ? `mailto:${email}?subject=${encodeURIComponent(subject)}&body=${encodeURIComponent(body)}` : null;
}
