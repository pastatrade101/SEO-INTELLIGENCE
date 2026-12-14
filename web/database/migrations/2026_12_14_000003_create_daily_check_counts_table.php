<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        // How many checks started and failed each day, for the admin
        // dashboard. Checks themselves are deleted after the keep time, so
        // the counts are kept here: numbers only, never a site or a visitor.
        Schema::create('daily_check_counts', function (Blueprint $table) {
            $table->date('day')->primary();
            $table->unsignedInteger('started')->default(0);
            $table->unsignedInteger('failed')->default(0);
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('daily_check_counts');
    }
};
