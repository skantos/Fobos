local LrTasks = import 'LrTasks'

local Sync = require 'FobosSync'

LrTasks.startAsyncTask(function()
  Sync.run(true)
end)
