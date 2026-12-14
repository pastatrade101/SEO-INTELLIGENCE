<?php

namespace App\Services;

use App\Models\ClientSite;
use DOMDocument;
use DOMElement;
use DOMXPath;
use GuzzleHttp\Exception\RequestException;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Psr\Http\Message\RequestInterface;
use Psr\Http\Message\UriInterface;

/**
 * Finds the forms and booking widgets on a client site's home and contact
 * pages, so the admin can pick which to watch. Nothing is submitted: each
 * form's address gets one plain visit to see whether the daily check can
 * visit it too.
 */
class FormFinder
{
    private const UA = 'SEOIntelligenceMonitor/1.0 (+https://seo.pastatrade101.com)';

    private const MAX_BYTES = 2 * 1024 * 1024;

    /** Tests swap the DNS-based public host check (MaintenanceEngine::publicHost). */
    public static ?\Closure $hostCheck = null;

    // Booking and appointment widgets, by the host their script loads from.
    public const WIDGETS = [
        'bokun.io' => 'Bókun',
        'fareharbor.com' => 'FareHarbor',
        'rezdy.com' => 'Rezdy',
        'checkfront.com' => 'Checkfront',
        'trekksoft.com' => 'TrekkSoft',
        'calendly.com' => 'Calendly',
        'cloudbeds.com' => 'Cloudbeds',
        'sirvoy.com' => 'Sirvoy',
        'beds24.com' => 'Beds24',
        'simplybook.me' => 'SimplyBook.me',
        'setmore.com' => 'Setmore',
        'acuityscheduling.com' => 'Acuity',
        'bookingkit.net' => 'bookingkit',
        'regiondo.com' => 'Regiondo',
        'peek.com' => 'Peek',
        'youcanbook.me' => 'YouCanBookMe',
        'littlehotelier.com' => 'Little Hotelier',
        'siteminder.com' => 'SiteMinder',
        'hotelrunner.com' => 'HotelRunner',
        'safaribookings.com' => 'SafariBookings',
    ];

    // Words in a link or its address that lead to the contact page.
    private const CONTACT = '/contact|kontakt|mawasiliano|wasiliana|enquir|inquir|get-in-touch|get in touch/i';

    /**
     * @return array{pages: list<array{url: string, label: string, status: int|null}>, found: list<array<string, mixed>>}
     */
    public function scan(ClientSite $site): array
    {
        $home = rtrim($site->url, '/').'/';
        $pages = [];
        $found = [];

        $first = $this->get($home);
        $pages[] = ['url' => $first['url'] ?? $home, 'label' => 'Home page', 'status' => $first['status']];
        $contact = null;
        if ($first['html'] !== null) {
            array_push($found, ...$this->read($first['html'], $first['url'], 'home page'));
            $contact = $this->contactLink($first['html'], $first['url'], $site);
        }
        $tries = $contact ? [$contact] : [rtrim($site->url, '/').'/contact', rtrim($site->url, '/').'/contact-us'];
        foreach ($tries as $url) {
            if ($this->samePage($url, $pages[0]['url'])) {
                continue;
            }
            $page = $this->get($url);
            if ($page['html'] === null && ! $contact) {
                continue;
            }
            $pages[] = ['url' => $page['url'] ?? $url, 'label' => 'Contact page', 'status' => $page['status']];
            if ($page['html'] !== null) {
                array_push($found, ...$this->read($page['html'], $page['url'], 'contact page'));
            }
            break;
        }

        // The same form on both pages (a footer form): keep the first.
        $seen = [];
        $found = array_values(array_filter($found, function ($f) use (&$seen) {
            $key = $f['kind'].'|'.($f['script'] ?? '').'|'.($f['selector'] ?? '').'|'.implode(',', $f['fields']);
            if (isset($seen[$key])) {
                return false;
            }

            return $seen[$key] = true;
        }));
        foreach ($found as $i => $f) {
            $found[$i] += $f['kind'] === 'form'
                ? $this->tryAction($f)
                : ['action_status' => null, 'skip_action' => false, 'note' => null];
        }

        return ['pages' => $pages, 'found' => $found];
    }

    /**
     * Forms and widgets on one page.
     *
     * @return list<array<string, mixed>>
     */
    public function read(string $html, string $pageUrl, string $where): array
    {
        $doc = new DOMDocument;
        $prev = libxml_use_internal_errors(true);
        $doc->loadHTML('<?xml encoding="UTF-8">'.$html, LIBXML_NONET | LIBXML_NOWARNING | LIBXML_NOERROR);
        libxml_clear_errors();
        libxml_use_internal_errors($prev);
        $xp = new DOMXPath($doc);
        $out = [];

        foreach ($xp->query('//form') as $form) {
            /** @var DOMElement $form */
            $fields = [];
            $hasPassword = false;
            $token = null;
            foreach ($xp->query('.//input|.//select|.//textarea', $form) as $el) {
                /** @var DOMElement $el */
                $name = trim($el->getAttribute('name'));
                $type = strtolower($el->getAttribute('type') ?: 'text');
                if ($el->tagName === 'input' && $type === 'password') {
                    $hasPassword = true;
                }
                if ($name === '') {
                    continue;
                }
                if ($el->tagName === 'input' && $type === 'hidden') {
                    if (self::isToken($name)) {
                        $token = trim($el->getAttribute('value')) !== '';
                    }

                    continue;
                }
                if ($el->tagName === 'input' && in_array($type, ['submit', 'button', 'image', 'reset'], true)) {
                    continue;
                }
                if (! in_array($name, $fields, true) && mb_strlen($name) <= 200) {
                    $fields[] = $name;
                }
            }
            if ($hasPassword || $fields === [] || self::isSearch($form, $fields)) {
                continue;
            }
            $id = trim($form->getAttribute('id'));
            $action = self::resolve($pageUrl, trim($form->getAttribute('action')));
            $type = self::formType($fields);
            $out[] = [
                'kind' => 'form',
                'page' => $pageUrl,
                'where' => $where,
                'name' => Str::limit("$type · $where", 200, ''),
                'type' => $type,
                'selector' => preg_match('/^[A-Za-z][\w-]*$/', $id) ? "#$id" : null,
                'fields' => array_slice($fields, 0, 40),
                'method' => strtolower($form->getAttribute('method') ?: 'get'),
                'action' => $action,
                'token' => $token,
                'script' => null,
            ];
        }

        $scripts = [];
        foreach ($xp->query('//script[@src]') as $s) {
            /** @var DOMElement $s */
            $src = self::resolve($pageUrl, trim($s->getAttribute('src')));
            $host = strtolower((string) parse_url((string) $src, PHP_URL_HOST));
            foreach (self::WIDGETS as $domain => $label) {
                if (($host === $domain || str_ends_with($host, '.'.$domain)) && ! isset($scripts[$host])) {
                    $scripts[$host] = true;
                    $out[] = [
                        'kind' => 'widget',
                        'page' => $pageUrl,
                        'where' => $where,
                        'name' => "Booking widget ($label) · $where",
                        'type' => "Booking widget ($label)",
                        'selector' => null,
                        'fields' => [],
                        'method' => null,
                        'action' => null,
                        'token' => null,
                        'script' => $host,
                    ];
                }
            }
        }

        return $out;
    }

    public static function isToken(string $name): bool
    {
        $n = strtolower($name);

        return str_contains($n, 'csrf') || str_contains($n, 'xsrf') || str_contains($n, 'nonce')
            || in_array($n, ['_token', 'authenticity_token', '__requestverificationtoken'], true);
    }

    /** @param list<string> $fields */
    private static function isSearch(DOMElement $form, array $fields): bool
    {
        if (strtolower($form->getAttribute('role')) === 'search') {
            return true;
        }

        return count($fields) === 1 && in_array(strtolower($fields[0]), ['s', 'q', 'search', 'query', 'keyword', 'keywords'], true);
    }

    /** @param list<string> $fields */
    private static function formType(array $fields): string
    {
        $all = strtolower(implode(' ', $fields));
        if (preg_match('/check.?in|arriv|depart|travel.?date|start.?date|guests|adults|pax/', $all)) {
            return 'Booking form';
        }
        if (preg_match('/message|comment|enquiry|inquiry|question|textarea/', $all)) {
            return 'Contact form';
        }
        if (count($fields) === 1 && str_contains($all, 'mail')) {
            return 'Newsletter form';
        }

        return 'Form';
    }

    private static function resolve(string $base, string $ref): ?string
    {
        if ($ref === '' || str_starts_with($ref, '#')) {
            return strtok($base, '#') ?: $base;
        }
        if (preg_match('~^[a-z][a-z0-9+.-]*:~i', $ref)) {
            return strtok($ref, '#') ?: $ref;
        }
        $b = parse_url($base);
        $origin = ($b['scheme'] ?? 'https').'://'.($b['host'] ?? '').(isset($b['port']) ? ':'.$b['port'] : '');
        if (str_starts_with($ref, '//')) {
            return ($b['scheme'] ?? 'https').':'.strtok($ref, '#');
        }
        if (str_starts_with($ref, '/')) {
            return $origin.strtok($ref, '#');
        }
        if (str_starts_with($ref, '?')) {
            return $origin.($b['path'] ?? '/').strtok($ref, '#');
        }
        $dir = preg_replace('~/[^/]*$~', '/', $b['path'] ?? '/');

        return $origin.$dir.strtok($ref, '#');
    }

    /** The first link on the page that leads to a contact page on the same site. */
    private function contactLink(string $html, string $pageUrl, ClientSite $site): ?string
    {
        $doc = new DOMDocument;
        $prev = libxml_use_internal_errors(true);
        $doc->loadHTML('<?xml encoding="UTF-8">'.$html, LIBXML_NONET | LIBXML_NOWARNING | LIBXML_NOERROR);
        libxml_clear_errors();
        libxml_use_internal_errors($prev);
        foreach ((new DOMXPath($doc))->query('//a[@href]') as $a) {
            /** @var DOMElement $a */
            $href = trim($a->getAttribute('href'));
            if ($href === '' || str_starts_with($href, '#') || preg_match('~^(mailto|tel|javascript|whatsapp):~i', $href)) {
                continue;
            }
            $url = self::resolve($pageUrl, $href);
            if (! $url || ! $this->onSite($url, $site)) {
                continue;
            }
            if (preg_match(self::CONTACT, (string) parse_url($url, PHP_URL_PATH)) || preg_match(self::CONTACT, trim($a->textContent))) {
                return $url;
            }
        }

        return null;
    }

    public function onSite(string $url, ClientSite $site): bool
    {
        $host = strtolower((string) parse_url($url, PHP_URL_HOST));
        $domain = $site->domain();

        return in_array(parse_url($url, PHP_URL_SCHEME), ['http', 'https'], true)
            && ($host === $domain || str_ends_with($host, '.'.$domain));
    }

    private function samePage(string $a, string $b): bool
    {
        $n = fn ($u) => rtrim(strtolower((string) preg_replace('~#.*$~', '', $u)), '/');

        return $n($a) === $n($b);
    }

    /**
     * Visits the address a form sends to, once and without sending
     * anything. When that plain visit fails, the daily check leaves the
     * address out (many handlers answer only to submissions) and says so.
     *
     * @param  array<string, mixed>  $f
     * @return array{action_status: int|null, skip_action: bool, note: string|null}
     */
    private function tryAction(array $f): array
    {
        $action = (string) $f['action'];
        if (! preg_match('~^https?://~i', $action)) {
            return ['action_status' => null, 'skip_action' => false, 'note' => 'It does not send to a web address, so the daily check will fail. Have the form fixed first.'];
        }
        if ($this->samePage($action, (string) $f['page'])) {
            return ['action_status' => null, 'skip_action' => false, 'note' => null];
        }
        $r = $this->get($action, 64 * 1024);
        $s = $r['status'];
        if ($s !== null && $s < 500 && ! in_array($s, [404, 410], true)) {
            return ['action_status' => $s, 'skip_action' => false, 'note' => null];
        }

        return [
            'action_status' => $s,
            'skip_action' => true,
            'note' => ($s === null ? 'The address it sends to did not answer a plain visit' : "The address it sends to answers HTTP $s to a plain visit")
                .', so only the form itself is checked. Send a test message by hand once.',
        ];
    }

    /**
     * One GET to a public address, following redirects to public hosts only.
     *
     * @return array{status: int|null, url: string|null, html: string|null}
     */
    private function get(string $url, int $max = self::MAX_BYTES): array
    {
        $public = self::$hostCheck ?? MaintenanceEngine::publicHost(...);
        if (! $public((string) parse_url($url, PHP_URL_HOST))) {
            return ['status' => null, 'url' => null, 'html' => null];
        }
        $final = $url;
        try {
            $res = Http::timeout(15)->connectTimeout(8)
                ->withHeaders(['User-Agent' => self::UA, 'Accept' => 'text/html,*/*;q=0.8'])
                ->withOptions([
                    'allow_redirects' => [
                        'max' => 5,
                        'protocols' => ['http', 'https'],
                        'on_redirect' => function (RequestInterface $req, $res, UriInterface $uri) use ($public) {
                            if (! $public($uri->getHost())) {
                                throw new MonitorException('redirect to a host that is not public');
                            }
                        },
                    ],
                    'on_stats' => function ($stats) use (&$final) {
                        $final = (string) $stats->getEffectiveUri();
                    },
                ])
                ->get($url);
        } catch (ConnectionException|MonitorException|RequestException) {
            return ['status' => null, 'url' => null, 'html' => null];
        }
        $body = substr($res->body(), 0, $max);
        $html = $res->successful() && str_contains(strtolower($res->header('Content-Type') ?: 'text/html'), 'html') ? $body : null;

        return ['status' => $res->status(), 'url' => $final, 'html' => $html];
    }
}
