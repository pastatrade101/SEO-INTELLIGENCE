<?php

namespace App\Mailbox\Provider;

use Symfony\Component\Mailer\Transport\Smtp\EsmtpTransport;

/**
 * Symfony's SMTP client, remembering how far it got: after the final "." the
 * server holds the whole message, so a broken connection there means "may or
 * may not have been sent".
 */
final class SmtpWire extends EsmtpTransport
{
    public string $stage = 'connect';

    public function executeCommand(string $command, array $codes): string
    {
        $this->stage = match (true) {
            $command === "\r\n.\r\n" => 'dot',
            $command === "DATA\r\n" => 'data',
            str_starts_with($command, 'MAIL FROM') => 'mail',
            str_starts_with($command, 'RCPT TO') => 'rcpt',
            default => $this->stage,
        };

        return parent::executeCommand($command, $codes);
    }
}
