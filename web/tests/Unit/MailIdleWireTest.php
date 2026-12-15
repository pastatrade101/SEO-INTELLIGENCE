<?php

namespace Tests\Unit;

use App\Mailbox\MailError;
use App\Mailbox\Provider\ImapWatch;
use App\Mailbox\Provider\ImapWire;
use Tests\TestCase;

/** IMAP IDLE against a scripted server: start, news while idling, partial lines, renewing, the server leaving. */
class MailIdleWireTest extends TestCase
{
    private const HELLO = "* CAPABILITY IMAP4rev1 IDLE UIDPLUS\r\nTAG1 OK done\r\n"
        ."* FLAGS (\\Seen)\r\n* 3 EXISTS\r\n* OK [UIDVALIDITY 42] ok\r\n* OK [UIDNEXT 9] ok\r\nTAG2 OK [READ-ONLY] done\r\n"
        ."+ idling\r\n";

    /** @return array{0: ImapWatch, 1: resource} the watch and the server's end */
    private function watch(): array
    {
        [$client, $server] = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, STREAM_IPPROTO_IP);
        stream_set_timeout($client, 2);
        fwrite($server, self::HELLO);

        return [ImapWatch::start(ImapWire::overStream($client), 'INBOX'), $server];
    }

    private static function sent($server): string
    {
        stream_set_blocking($server, false);
        $sent = (string) stream_get_contents($server);
        stream_set_blocking($server, true);

        return $sent;
    }

    public function test_news_while_idling_is_read_without_waiting(): void
    {
        [$watch, $server] = $this->watch();
        $this->assertSame([], $watch->changes(), 'nothing yet, and no waiting');

        fwrite($server, "* 4 EXISTS\r\n* 1 RECENT\r\n");
        $this->assertSame(['new'], $watch->changes());

        fwrite($server, "* OK Still here\r\n");
        $this->assertSame([], $watch->changes(), 'keep-alives are not news');

        fwrite($server, '* 2 EXPU');
        $this->assertSame([], $watch->changes(), 'half a line waits for the rest');
        fwrite($server, "NGE\r\n* 3 FETCH (FLAGS (\\Seen))\r\n");
        $this->assertSame(['changed'], $watch->changes());

        $sent = self::sent($server);
        $this->assertStringContainsString("TAG2 EXAMINE \"INBOX\"\r\n", $sent, 'watching never opens the inbox for writing');
        $this->assertStringContainsString("TAG3 IDLE\r\n", $sent);
    }

    public function test_renewing_keeps_news_that_came_meanwhile(): void
    {
        [$watch, $server] = $this->watch();
        self::sent($server);

        fwrite($server, "* 5 EXISTS\r\nTAG3 OK Idle completed\r\n+ idling\r\n");
        $this->assertSame(['new'], $watch->renew());
        $this->assertSame("DONE\r\nTAG4 IDLE\r\n", self::sent($server));

        fwrite($server, "TAG4 NO too long\r\n");
        $this->assertSame(['closed'], $watch->changes());
    }

    public function test_the_server_leaving_closes_the_watch(): void
    {
        [$watch, $server] = $this->watch();
        fwrite($server, "* BYE Server shutting down\r\n");
        $this->assertSame(['closed'], $watch->changes());

        [$watch, $server] = $this->watch();
        fclose($server);
        $this->assertSame(['closed'], $watch->changes());
        $this->assertSame(['closed'], $watch->renew());
    }

    public function test_a_server_without_idle_is_told_plainly(): void
    {
        [$client, $server] = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, STREAM_IPPROTO_IP);
        stream_set_timeout($client, 2);
        fwrite($server, "* CAPABILITY IMAP4rev1 UIDPLUS\r\nTAG1 OK done\r\n");
        try {
            ImapWatch::start(ImapWire::overStream($client), 'INBOX');
            $this->fail('watched without IDLE');
        } catch (MailError $e) {
            $this->assertSame('unsupported', $e->kind);
        }
        $this->assertStringNotContainsString('IDLE', self::sent($server));
    }

    public function test_server_lines_become_plain_events(): void
    {
        $this->assertSame(['new', 'changed'], ImapWatch::read(['* 7 EXISTS', '* 7 RECENT', '* 2 EXPUNGE', '* 1 FETCH (FLAGS ())', '* 8 EXISTS']));
        $this->assertSame([], ImapWatch::read(['* OK Still here', '']));
        $this->assertSame(['closed'], ImapWatch::read(['* BYE idle timeout']));
    }
}
