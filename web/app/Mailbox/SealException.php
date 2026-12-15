<?php

namespace App\Mailbox;

use RuntimeException;

/** A password could not be sealed or opened. The message is plain words and never holds a secret. */
final class SealException extends RuntimeException {}
