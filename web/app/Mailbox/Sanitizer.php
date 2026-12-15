<?php

namespace App\Mailbox;

use DOMDocument;
use DOMElement;
use DOMXPath;
use Symfony\Component\HtmlSanitizer\HtmlSanitizer;
use Symfony\Component\HtmlSanitizer\HtmlSanitizerConfig;
use Symfony\Component\HtmlSanitizer\Visitor\AttributeSanitizer\AttributeSanitizerInterface;

/**
 * Makes an e-mail's HTML safe to show: an allow-list of elements and
 * attributes (no scripts, event handlers, forms, frames or javascript:
 * links), no url()/expression() in styles, pictures sent inside the e-mail
 * (cid:) filled in as data: images, and pictures from the internet parked in
 * data-zm-src until someone asks to see them (they can tell the sender the
 * e-mail was opened). The page still shows it in a sandboxed frame.
 */
final class Sanitizer
{
    private const INLINE_IMAGE_MAX = 400_000;

    private const DATA_IMAGE = '#^data:image/(png|gif|jpe?g|webp);base64,[a-z0-9+/=\s]+$#i';

    /**
     * @param  list<array{content_type: string, cid: ?string, content: string}>  $attachments
     * @return array{html: string, remote_images: int}
     */
    public static function clean(string $html, array $attachments = []): array
    {
        $html = self::inlineCid($html, $attachments);
        $safe = (new HtmlSanitizer(self::config()))->sanitize($html);

        return self::parkRemoteImages($safe);
    }

    /** The HTML with every parked picture (or those of the listed messages) shown again. */
    public static function showImages(string $html): string
    {
        return str_replace(' data-zm-src="', ' src="', $html);
    }

    private static function config(): HtmlSanitizerConfig
    {
        $layout = ['style', 'align', 'valign', 'width', 'height', 'bgcolor', 'border', 'cellpadding', 'cellspacing', 'colspan', 'rowspan', 'dir', 'lang', 'title'];
        $config = (new HtmlSanitizerConfig)
            ->allowSafeElements()
            ->allowLinkSchemes(['http', 'https', 'mailto', 'tel'])
            ->allowMediaSchemes(['http', 'https', 'data'])
            ->allowRelativeLinks(false)
            ->allowRelativeMedias(false)
            ->allowElement('center', $layout)
            ->allowElement('font', array_merge($layout, ['color', 'face', 'size']))
            ->forceAttribute('a', 'target', '_blank')
            ->forceAttribute('a', 'rel', 'noopener noreferrer nofollow')
            ->withAttributeSanitizer(new StyleSanitizer)
            ->withMaxInputLength(Mime::MAX_HTML + 100_000);
        foreach ($layout as $attribute) {
            $config = $config->allowAttribute($attribute, '*');
        }

        return $config;
    }

    private static function inlineCid(string $html, array $attachments): string
    {
        $byCid = [];
        foreach ($attachments as $a) {
            if (($a['cid'] ?? null) && str_starts_with($a['content_type'], 'image/') && strlen($a['content']) <= self::INLINE_IMAGE_MAX
                && preg_match('#^image/(png|gif|jpe?g|webp)$#', $a['content_type'])) {
                $byCid[strtolower($a['cid'])] = 'data:'.$a['content_type'].';base64,'.base64_encode($a['content']);
            }
        }

        return preg_replace_callback('/(["\'])cid:([^"\']+)\1/i', function ($m) use ($byCid) {
            $uri = $byCid[strtolower(trim($m[2], '<> '))] ?? null;

            return $uri !== null ? $m[1].$uri.$m[1] : $m[1].$m[1];
        }, $html) ?? $html;
    }

    /** @return array{html: string, remote_images: int} */
    private static function parkRemoteImages(string $html): array
    {
        if (trim($html) === '') {
            return ['html' => '', 'remote_images' => 0];
        }
        $doc = new DOMDocument;
        $previous = libxml_use_internal_errors(true);
        $doc->loadHTML('<?xml encoding="utf-8"?><div id="zm-root">'.$html.'</div>', LIBXML_HTML_NOIMPLIED | LIBXML_HTML_NODEFDTD | LIBXML_NONET);
        libxml_clear_errors();
        libxml_use_internal_errors($previous);

        $remote = 0;
        foreach ((new DOMXPath($doc))->query('//img') as $img) {
            /** @var DOMElement $img */
            $src = trim($img->getAttribute('src'));
            if ($src === '') {
                continue;
            }
            if (preg_match('#^https?://#i', $src)) {
                $img->removeAttribute('src');
                $img->setAttribute('data-zm-src', $src);
                $remote++;
            } elseif (! preg_match(self::DATA_IMAGE, $src)) {
                $img->removeAttribute('src');
            }
        }
        $root = $doc->getElementById('zm-root');
        $out = '';
        foreach ($root?->childNodes ?? [] as $child) {
            $out .= $doc->saveHTML($child);
        }

        return ['html' => $out, 'remote_images' => $remote];
    }
}

/** Styles keep their layout and colours, never anything that loads or runs. */
final class StyleSanitizer implements AttributeSanitizerInterface
{
    public function getSupportedElements(): ?array
    {
        return null;
    }

    public function getSupportedAttributes(): ?array
    {
        return ['style'];
    }

    public function sanitizeAttribute(string $element, string $attribute, string $value, HtmlSanitizerConfig $config): ?string
    {
        $v = html_entity_decode($value, ENT_QUOTES | ENT_HTML5, 'UTF-8');
        $v = preg_replace('#/\*.*?\*/#s', '', $v) ?? '';
        $v = preg_replace('/\\\\[0-9a-f]{1,6}\s?/i', '', $v) ?? '';
        if (preg_match('/url\s*\(|expression|javascript:|vbscript:|behaviou?r\s*:|-moz-binding|@import|position\s*:\s*fixed/i', $v)) {
            $v = implode(';', array_filter(explode(';', $v), fn ($d) => ! preg_match('/url\s*\(|expression|javascript:|vbscript:|behaviou?r\s*:|-moz-binding|@import|position\s*:\s*fixed/i', $d)));
        }
        $v = trim($v, " ;\t\n");

        return $v === '' ? null : $v;
    }
}
