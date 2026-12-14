<?php

namespace App\Services;

use RuntimeException;

/** A client site cannot be added or changed; the message is shown to the admin as is. */
class MonitorException extends RuntimeException {}
