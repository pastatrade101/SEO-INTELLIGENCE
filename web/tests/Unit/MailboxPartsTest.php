<?php

namespace Tests\Unit;

use App\Mailbox\Hosts;
use App\Mailbox\MailError;
use App\Mailbox\Mime;
use App\Mailbox\Provider\DevMailbox;
use App\Mailbox\Provider\ImapSession;
use App\Mailbox\Provider\ImapWire;
use App\Mailbox\Sanitizer;
use App\Mailbox\Sealer;
use App\Mailbox\SealException;
use App\Mailbox\Syncer;
use DateTimeImmutable;
use Tests\TestCase;

/** The mail module's pure parts: sealing, server names, parsing, safe HTML, and the IMAP reader. */
class MailboxPartsTest extends TestCase
{
    private static function key(string $seed = 'a'): string
    {
        return base64_encode(str_repeat($seed, 32));
    }

    public function test_a_sealed_password_opens_only_for_its_mailbox_and_never_shows(): void
    {
        $s = new Sealer(self::key());
        $sealed = $s->seal('hunter2-Secret!', 7);

        $this->assertStringNotContainsString('hunter2', $sealed);
        $this->assertStringStartsWith('v1.', $sealed);
        $this->assertSame('hunter2-Secret!', $s->open($sealed, 7));
        $this->assertNotSame($sealed, $s->seal('hunter2-Secret!', 7), 'each seal uses a new IV');

        $this->expectException(SealException::class);
        $s->open($sealed, 8);
    }

    public function test_tampered_text_and_a_wrong_key_are_refused(): void
    {
        $s = new Sealer(self::key());
        $sealed = $s->seal('pw', 1);
        $parts = explode('.', $sealed);
        // Change one character for sure (reversing a short part can leave it the same).
        $parts[4][0] = $parts[4][0] === 'A' ? 'B' : 'A';
        foreach ([implode('.', $parts), 'v2.x.y.z.w', 'plain'] as $bad) {
            try {
                $s->open($bad, 1);
                $this->fail('opened tampered text');
            } catch (SealException) {
                $this->addToAssertionCount(1);
            }
        }
        $this->expectException(SealException::class);
        (new Sealer(self::key('b')))->open($sealed, 1);
    }

    public function test_the_previous_key_still_opens_and_asks_for_resealing(): void
    {
        $old = new Sealer(self::key('o'));
        $sealed = $old->seal('pw', 3);
        $now = new Sealer(self::key('n'), self::key('o'));

        $this->assertSame('pw', $now->open($sealed, 3));
        $this->assertTrue($now->needsReseal($sealed));
        $this->assertFalse($now->needsReseal($now->seal('pw', 3)));
    }

    public function test_no_key_or_a_bad_key_means_no_mailboxes(): void
    {
        $this->assertFalse((new Sealer(null))->ready());
        $this->assertStringContainsString('MAILBOX_SECRET_KEY', (string) (new Sealer(''))->problem());
        $this->assertStringContainsString('32 random bytes', (string) (new Sealer('c2hvcnQ='))->problem());
        $this->expectException(SealException::class);
        (new Sealer(null))->seal('pw', 1);
    }

    public function test_only_public_server_names_on_mail_ports_are_accepted(): void
    {
        $hosts = new Hosts(fn (string $h) => match ($h) {
            'imap.hostinger.com' => ['2a02:4780::1', '153.92.0.10'],
            'evil.example.com' => ['10.0.0.5'],
            'cgnat.example.com' => ['100.64.1.1'],
            default => [],
        });

        $this->assertSame('153.92.0.10', $hosts->check('imap.hostinger.com', 993, Hosts::IMAP_PORTS));
        foreach ([
            ['127.0.0.1', 993, 'IP address'],
            ['[::1]', 993, 'IP address'],
            ['mail.internal', 993, 'public server names'],
            ['localhost', 993, 'server name'],
            ['imap.hostinger.com', 22, 'port'],
            ['evil.example.com', 993, 'public server names'],
            ['cgnat.example.com', 993, 'public server names'],
            ['nowhere.example.com', 993, 'not found'],
        ] as [$host, $port, $words]) {
            try {
                $hosts->check($host, $port, Hosts::IMAP_PORTS);
                $this->fail("{$host}:{$port} was accepted");
            } catch (MailError $e) {
                $this->assertSame('host', $e->kind);
                $this->assertStringContainsString($words, $e->getMessage());
            }
        }
    }

    public function test_html_is_made_safe_and_pictures_from_the_internet_wait(): void
    {
        $png = base64_decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==');
        $html = '<p onclick="steal()">Hi <script>alert(1)</script><a href="javascript:alert(1)">x</a><a href="https://ok.example/">ok</a></p>'
            .'<form action="https://phish.example"><input name="pw"></form><iframe src="https://e.example"></iframe>'
            .'<img src="cid:logo"><img src="https://track.example/o.gif"><img src="data:text/html;base64,PHNjcmlwdD4=">'
            .'<div style="color:red;background:url(https://t.example/x.png);width:10px">s</div><div style="x:expression(alert(1))">e</div>';
        $r = Sanitizer::clean($html, [['content_type' => 'image/png', 'cid' => 'logo', 'content' => $png]]);
        $out = $r['html'];

        $this->assertSame(1, $r['remote_images']);
        foreach (['<script', 'onclick', 'javascript:', '<form', '<input', '<iframe', 'url(', 'expression', 'data:text/html', ' src="https://track'] as $bad) {
            $this->assertStringNotContainsString($bad, $out, $bad);
        }
        $this->assertStringContainsString('data-zm-src="https://track.example/o.gif"', $out);
        $this->assertStringContainsString('src="data:image/png;base64,', $out);
        $this->assertStringContainsString('href="https://ok.example/"', $out);
        $this->assertStringContainsString('rel="noopener noreferrer nofollow"', $out);
        $this->assertStringContainsString('color:red', $out);
        $this->assertStringContainsString('src="https://track.example/o.gif"', Sanitizer::showImages($out));
    }

    public function test_an_email_is_read_into_what_is_stored(): void
    {
        $raw = DevMailbox::message([
            'id' => 'm1@example.test', 'from' => '=?UTF-8?Q?J=C3=B6rg_M?= <Jorg@Example.TEST>', 'to' => '"Info" <info@example.test>',
            'subject' => 'Ofa ya bei – quote', 'in_reply_to' => 'p1@example.test', 'references' => 'r0@example.test p1@example.test',
            'html' => '<p>Hello<br>there</p>', 'attach' => ['quote.pdf' => '%PDF-1.4 test'], 'auto' => true,
        ]);
        $p = Mime::parse($raw);

        $this->assertSame('m1@example.test', $p['key']);
        $this->assertSame('p1@example.test', $p['in_reply_to']);
        $this->assertSame(['r0@example.test', 'p1@example.test'], $p['references']);
        $this->assertSame(['name' => 'Jörg M', 'address' => 'jorg@example.test'], $p['from']);
        $this->assertSame([['name' => 'Info', 'address' => 'info@example.test']], $p['to']);
        $this->assertSame('Ofa ya bei – quote', $p['subject']);
        $this->assertSame("Hello\nthere", $p['text']);
        $this->assertTrue($p['automatic']);
        $this->assertSame('quote.pdf', $p['attachments'][0]['filename']);
        $this->assertSame('%PDF-1.4 test', $p['attachments'][0]['content']);

        $noId = DevMailbox::message(['from' => 'a@example.test', 'subject' => 'No id', 'text' => 'x', 'date' => 1765000000]);
        $this->assertStringStartsWith('hash:', Mime::parse($noId)['key']);
        $this->assertSame(Mime::parse($noId)['key'], Mime::parse($noId)['key'], 'stable without a Message-ID');

        $this->assertSame('Hello', Mime::baseSubject('Re: Fwd: RE: Hello'));
        $this->assertSame('Thanks! See you', Mime::snippet("Thanks!\n> old\nSee you"));
        $this->assertTrue(Syncer::isMonitorTest('We received: SITE MONITOR TEST – please ignore (SM-1A2B3C4D)'));
        $this->assertTrue(Syncer::isMonitorTest('Weekly site monitor check, reference SM-0F0F0F0F'));
        $this->assertFalse(Syncer::isMonitorTest('Monitor prices SM-12'));
    }

    public function test_the_imap_reader_understands_a_real_server_conversation(): void
    {
        [$client, $server] = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, STREAM_IPPROTO_IP);
        $one = "Message-ID: <a1@example.test>\r\nFrom: ann@example.test\r\nSubject: Hi\r\n\r\nBody with ) and {braces}\r\n";
        fwrite($server, implode('', [
            "* LIST (\\HasNoChildren) \".\" \"INBOX\"\r\n* LIST (\\HasNoChildren \\Sent) \".\" \"INBOX.Sent\"\r\n* LIST (\\Noselect \\HasChildren) \".\" \"Shared\"\r\n* LIST (\\HasNoChildren) \".\" \"INBOX.Caf&AOk-\"\r\nTAG1 OK done\r\n",
            "* FLAGS (\\Seen)\r\n* 1 EXISTS\r\n* OK [UIDVALIDITY 42] ok\r\n* OK [UIDNEXT 8] ok\r\nTAG2 OK [READ-ONLY] done\r\n",
            "* SEARCH 7\r\nTAG3 OK done\r\n",
            '* 1 FETCH (UID 7 FLAGS (\\Seen \\Flagged) BODY[] {'.strlen($one)."}\r\n{$one})\r\nTAG4 OK done\r\n",
            "* SEARCH\r\nTAG5 OK done\r\n",
        ]));
        $s = new ImapSession(ImapWire::overStream($client));

        $folders = $s->folders();
        $this->assertSame(['inbox', 'sent', null, null], array_column($folders, 'special_use'));
        $this->assertSame([true, true, false, true], array_column($folders, 'selectable'));
        $this->assertSame('Café', $folders[3]['name']);
        $this->assertSame(['uidvalidity' => 42, 'uidnext' => 8, 'exists' => 1], $s->open('INBOX'));
        $this->assertSame([7], $s->search(new DateTimeImmutable('2026-09-01')));
        $this->assertSame([7 => ['raw' => $one, 'flags' => ['\\Seen', '\\Flagged']]], $s->fetch([7]));
        $this->assertSame([], $s->search(null));

        stream_set_blocking($server, false);
        $sent = stream_get_contents($server);
        $this->assertStringContainsString('TAG2 EXAMINE "INBOX"', $sent, 'reading never selects a folder for writing');
        $this->assertStringContainsString('TAG3 UID SEARCH SINCE 1-Sep-2026', $sent);
        $this->assertStringContainsString('TAG4 UID FETCH 7:7 (BODY.PEEK[] FLAGS)', $sent, 'reading never marks mail read');
    }
}
