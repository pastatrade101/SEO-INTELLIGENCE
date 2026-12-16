<?php

namespace App\Mailbox;

use App\Models\MailMessage;
use Illuminate\Support\Facades\Log;
use Throwable;

/**
 * Mail from the site's own forms that the mail server files in Junk goes back
 * to the inbox. The quote and request forms send from our own domain with the
 * visitor as Reply-To, and Hostinger junks exactly that when the visitor uses
 * Gmail or Yahoo, though the mail passes SPF, DKIM and DMARC (16 Dec 2026).
 *
 * Only for a sender in MAILBOX_RESCUE_FROM, and only when the receiving
 * server vouches for it: the topmost Authentication-Results header, written
 * by a server named in MAILBOX_RESCUE_SERVERS, must say DKIM or DMARC passed
 * for the sender's own domain. A forged From, or a forged header lower down,
 * stays in Junk. Only mail newly found in Junk is looked at, so a message the
 * person moves to Junk themselves stays there.
 */
final class JunkRescue
{
    /** @return list<string> the senders whose mail is rescued, lowercased */
    public static function senders(): array
    {
        $list = preg_split('/[\s,;]+/', strtolower((string) config('mailbox.rescue_from')), -1, PREG_SPLIT_NO_EMPTY) ?: [];

        return array_values(array_filter($list, fn ($a) => filter_var($a, FILTER_VALIDATE_EMAIL) !== false));
    }

    public static function enabled(): bool
    {
        return self::senders() !== [];
    }

    public static function trustedSender(string $from): bool
    {
        return in_array(strtolower(trim($from)), self::senders(), true);
    }

    /**
     * Whether the receiving server says this message really came from the
     * From address's domain: DKIM signed by it, or DMARC passed for it.
     */
    public static function authentic(string $raw, string $from): bool
    {
        $at = strrpos($from, '@');
        if ($at === false) {
            return false;
        }
        $domain = strtolower(substr($from, $at + 1));
        // Only the header block, unfolded: text in the body proves nothing.
        $head = preg_split("/\r?\n\r?\n/", $raw, 2)[0] ?? '';
        $head = preg_replace("/\r?\n[ \t]+/", ' ', $head) ?? '';
        // The topmost one is the receiving server's own; anything below it came with the message.
        if (preg_match('/^Authentication-Results:[ \t]*(.*)$/mi', $head, $m) !== 1) {
            return false;
        }
        $parts = array_map('trim', explode(';', self::withoutComments($m[1])));
        $server = strtolower(preg_split('/\s+/', (string) array_shift($parts))[0] ?? '');
        if (! self::trustedServer($server)) {
            return false;
        }
        foreach ($parts as $part) {
            if (preg_match('/^dkim\s*=\s*pass\b.*?\bheader\.d\s*=\s*"?([a-z0-9.-]+)/i', $part, $x) === 1 && strtolower(rtrim($x[1], '.')) === $domain) {
                return true;
            }
            if (preg_match('/^dmarc\s*=\s*pass\b.*?\bheader\.from\s*=\s*"?([a-z0-9.-]+)/i', $part, $x) === 1 && strtolower(rtrim($x[1], '.')) === $domain) {
                return true;
            }
        }

        return false;
    }

    /**
     * Moves one newly stored Junk message to the inbox when it qualifies.
     * Never throws: a rescue that fails leaves the message in Junk.
     */
    public static function rescue(MailMessage $message, string $raw): bool
    {
        try {
            if (! self::trustedSender($message->from_address) || ! self::authentic($raw, $message->from_address)) {
                return false;
            }
            $moved = Actions::apply($message->newCollection([$message]), 'not_spam') > 0;
            if ($moved) {
                Log::info('mail: moved the site\'s own mail out of Junk', ['account' => $message->mail_account_id, 'message' => $message->id]);
            }

            return $moved;
        } catch (Throwable $e) {
            Log::warning('mail: could not move a message out of Junk', ['message' => $message->id, 'error' => $e::class.': '.mb_substr($e->getMessage(), 0, 200)]);

            return false;
        }
    }

    private static function trustedServer(string $server): bool
    {
        if ($server === '') {
            return false;
        }
        foreach (preg_split('/[\s,;]+/', strtolower((string) config('mailbox.rescue_servers')), -1, PREG_SPLIT_NO_EMPTY) ?: [] as $name) {
            $name = ltrim($name, '.');
            if ($server === $name || str_ends_with($server, '.'.$name)) {
                return true;
            }
        }

        return false;
    }

    /** Drops (comments), which may hold anything, so a ';' or "header.d=" inside one is never read. */
    private static function withoutComments(string $value): string
    {
        $out = '';
        $depth = 0;
        foreach (str_split($value) as $c) {
            if ($c === '(') {
                $depth++;
            } elseif ($c === ')' && $depth > 0) {
                $depth--;
            } elseif ($depth === 0) {
                $out .= $c;
            }
        }

        return $out;
    }
}
