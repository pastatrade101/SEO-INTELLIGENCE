<?php

namespace App\Mailbox\Provider;

/**
 * Sample mail for the in-memory mailbox, and a small builder for raw
 * e-mails (tests use it too). Every address is on example.test, so nothing
 * here can reach a real person.
 */
final class DevMailbox
{
    public static function seed(array &$state): void
    {
        $day = 86400;
        $now = time();
        $put = function (string $folder, array $o, array $flags, int $ago) use (&$state, $now) {
            $o['date'] ??= $now - $ago;
            FakeProvider::append($state, $folder, self::message($o), $flags, $o['date']);
        };

        $put('INBOX', ['id' => 'q1@portfolio.example.test', 'from' => 'Amina Juma <amina@client.example.test>', 'subject' => 'Website quote request',
            'text' => "Name: Amina Juma\nCompany: Safari Lodge Ltd\nService: New website + SEO\n\nHello, we need a new site for our lodge before March. What would it cost?"], ['\\Seen'], 6 * $day);
        $put('INBOX.Sent', ['id' => 'q1-reply@pastatrade101.example.test', 'from' => 'Pastatrade101 <info@pastatrade101.example.test>', 'to' => 'amina@client.example.test',
            'subject' => 'Re: Website quote request', 'in_reply_to' => 'q1@portfolio.example.test',
            'text' => "Hi Amina,\n\nThanks for writing. A five-page site with SEO set-up is about USD 900. Shall we have a short call?\n\n> Hello, we need a new site for our lodge before March."], ['\\Seen'], 5 * $day);
        $put('INBOX', ['id' => 'q1-again@client.example.test', 'from' => 'Amina Juma <amina@client.example.test>', 'subject' => 'Re: Website quote request',
            'in_reply_to' => 'q1-reply@pastatrade101.example.test', 'references' => 'q1@portfolio.example.test q1-reply@pastatrade101.example.test',
            'text' => "Yes please, Thursday at 10:00 works.\n\n> Shall we have a short call?"], [], 2 * $day);
        $put('INBOX', ['id' => 'seo1@seo.example.test', 'from' => 'SEO Check <no-reply@seo.example.test>', 'subject' => 'Quote request from SEO Check: tours.example.test',
            'html' => '<h2>New quote request</h2><p><b>Site:</b> tours.example.test<br><b>Name:</b> Peter Mollel</p><p>Please fix the 12 high findings.</p><img src="https://tracker.example.test/open.gif" width="1" height="1">',
            'auto' => true], [], $day);
        $put('INBOX', ['id' => 'test1@goldfinch.example.test', 'from' => 'Goldfinch Adventures <hello@goldfinch.example.test>', 'subject' => 'We received your message: SITE MONITOR TEST – please ignore (SM-1A2B3C4D)',
            'text' => "Thank you Site Monitor (test), we will reply soon.\n\nYour message: This is the automatic weekly test of your website contact form by Pastatrade101. Reference SM-1A2B3C4D."], [], 3 * $day);
        $put('INBOX', ['id' => 'inv1@hosting.example.test', 'from' => 'Hosting Billing <billing@hosting.example.test>', 'subject' => 'Invoice INV-2041 for December',
            'text' => 'Your invoice is attached.', 'attach' => ['invoice-INV-2041.pdf' => "%PDF-1.4\n% sample invoice\n"]], ['\\Flagged'], 4 * 3600);
        $put('INBOX', ['id' => 'logo@client2.example.test', 'from' => 'Neema <neema@client2.example.test>', 'subject' => 'Our new logo',
            'html' => '<p>Here is the logo for the footer:</p><p><img src="cid:logo1" alt="logo"></p><p>Thanks!</p>',
            'inline' => ['logo1' => base64_decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==')]], [], 1800);
        $put('INBOX.Junk', ['id' => 'spam1@spam.example.test', 'from' => 'Winner <prize@spam.example.test>', 'subject' => 'You won a prize', 'text' => 'Click here.'], [], 2 * $day);
    }

    /**
     * A raw e-mail. Keys: id, from, to, cc, subject, text, html, in_reply_to, references, date (unix),
     * auto (bool), attach (name => bytes), inline (content-id => PNG bytes).
     */
    public static function message(array $o): string
    {
        $eol = "\r\n";
        $h = [];
        if (! empty($o['id'])) {
            $h[] = 'Message-ID: <'.$o['id'].'>';
        }
        $h[] = 'From: '.($o['from'] ?? 'Someone <someone@example.test>');
        $h[] = 'To: '.($o['to'] ?? 'Pastatrade101 <info@pastatrade101.example.test>');
        if (! empty($o['cc'])) {
            $h[] = 'Cc: '.$o['cc'];
        }
        $h[] = 'Subject: '.mb_encode_mimeheader($o['subject'] ?? '(no subject)', 'UTF-8', 'Q');
        $h[] = 'Date: '.date(DATE_RFC2822, $o['date'] ?? time());
        if (! empty($o['in_reply_to'])) {
            $h[] = 'In-Reply-To: <'.$o['in_reply_to'].'>';
        }
        if (! empty($o['references'])) {
            $h[] = 'References: '.implode(' ', array_map(fn ($r) => "<{$r}>", preg_split('/\s+/', trim($o['references']))));
        }
        if (! empty($o['auto'])) {
            $h[] = 'Auto-Submitted: auto-generated';
        }
        $h[] = 'MIME-Version: 1.0';

        $body = isset($o['html'])
            ? ['Content-Type: text/html; charset=utf-8', $o['html']]
            : ['Content-Type: text/plain; charset=utf-8', $o['text'] ?? ''];
        if (empty($o['attach']) && empty($o['inline'])) {
            return implode($eol, $h).$eol.$body[0].$eol.$eol.$body[1].$eol;
        }

        $b = 'b'.substr(sha1(json_encode($o)), 0, 12);
        $parts = ["--{$b}{$eol}{$body[0]}{$eol}{$eol}{$body[1]}{$eol}"];
        foreach ($o['inline'] ?? [] as $cid => $png) {
            $parts[] = "--{$b}{$eol}Content-Type: image/png{$eol}Content-ID: <{$cid}>{$eol}Content-Disposition: inline; filename=\"{$cid}.png\"{$eol}Content-Transfer-Encoding: base64{$eol}{$eol}".chunk_split(base64_encode($png), 76, $eol);
        }
        foreach ($o['attach'] ?? [] as $name => $bytes) {
            $type = str_ends_with($name, '.pdf') ? 'application/pdf' : 'application/octet-stream';
            $parts[] = "--{$b}{$eol}Content-Type: {$type}; name=\"{$name}\"{$eol}Content-Disposition: attachment; filename=\"{$name}\"{$eol}Content-Transfer-Encoding: base64{$eol}{$eol}".chunk_split(base64_encode($bytes), 76, $eol);
        }
        $type = empty($o['inline']) ? 'multipart/mixed' : 'multipart/related';

        return implode($eol, $h).$eol."Content-Type: {$type}; boundary=\"{$b}\"".$eol.$eol.implode('', $parts)."--{$b}--{$eol}";
    }
}
