<?php

namespace App\Mailbox\Provider;

use App\Mailbox\MailError;
use App\Mailbox\SendError;

/** Opens sessions to mail servers. ImapProvider for real servers; FakeProvider in tests and local demos. */
interface MailProvider
{
    /**
     * @param  array{host: string, port: int, security: string, username: string}  $server
     *
     * @throws MailError
     */
    public function connect(array $server, string $password): MailSession;

    /**
     * Watches one folder for changes (IMAP IDLE).
     *
     * @param  array{host: string, port: int, security: string, username: string}  $server
     *
     * @throws MailError kind 'unsupported' when the server cannot announce changes
     */
    public function watch(array $server, string $password, string $folder): MailWatch;

    /**
     * Sends one message over SMTP.
     *
     * @param  array{host: string, port: int, security: string, username: string}  $server  the outgoing server
     * @param  list<string>  $recipients  every To, Cc and Bcc address
     * @return string the server's answer
     *
     * @throws SendError|MailError
     */
    public function send(array $server, string $password, string $from, array $recipients, string $raw): string;

    /**
     * Signs in to the outgoing server without sending anything.
     *
     * @throws SendError|MailError
     */
    public function checkSending(array $server, string $password): void;
}
